#![no_std]
#![allow(deprecated)]

//! Cuotita collective fund — core (accounting, membership, contributions,
//! governance, claimable withdrawals and dissolution).
//!
//! Implements docs/protocol/SPEC.md §4–§7, §8.4, §8.5, §9–§11.
//! Disbursement modules (quorum requests, rotation, goal) build on this core.
//! Testnet prototype: not audited.

mod requests;
mod types;

#[cfg(test)]
mod test;

pub use types::*;

use soroban_sdk::{contract, contractimpl, token, Address, BytesN, Env, Symbol, Vec};

const INSTANCE_BUMP: u32 = 120_960; // ~7 days at 5 s ledgers
const INSTANCE_THRESHOLD: u32 = 60_480;
const ENTRY_BUMP: u32 = 518_400; // ~30 days
const ENTRY_THRESHOLD: u32 = 259_200;

#[contract]
pub struct CuotitaFund;

// ---------------------------------------------------------------- helpers

fn config(env: &Env) -> Result<FundConfig, Error> {
    env.storage()
        .instance()
        .get(&DataKey::Config)
        .ok_or(Error::NotInitialized)
}

fn totals(env: &Env) -> Totals {
    env.storage().instance().get(&DataKey::Totals).unwrap_or_default()
}

fn put_totals(env: &Env, t: &Totals) {
    env.storage().instance().set(&DataKey::Totals, t);
}

fn bump_instance(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(INSTANCE_THRESHOLD, INSTANCE_BUMP);
}

fn get_member(env: &Env, who: &Address) -> Option<Member> {
    env.storage().persistent().get(&DataKey::Member(who.clone()))
}

fn put_member(env: &Env, who: &Address, m: &Member) {
    let key = DataKey::Member(who.clone());
    env.storage().persistent().set(&key, m);
    env.storage()
        .persistent()
        .extend_ttl(&key, ENTRY_THRESHOLD, ENTRY_BUMP);
}

fn active_member(env: &Env, who: &Address) -> Result<Member, Error> {
    match get_member(env, who) {
        Some(m) if m.status == MemberStatus::Active => Ok(m),
        _ => Err(Error::NotMember),
    }
}

fn member_list(env: &Env) -> Vec<Address> {
    env.storage()
        .instance()
        .get(&DataKey::MemberList)
        .unwrap_or(Vec::new(env))
}

fn remove_from_list(env: &Env, who: &Address) {
    let list = member_list(env);
    let mut out = Vec::new(env);
    for a in list.iter() {
        if &a != who {
            out.push_back(a);
        }
    }
    env.storage().instance().set(&DataKey::MemberList, &out);
}

fn active_members(env: &Env) -> Vec<Address> {
    let mut out = Vec::new(env);
    for a in member_list(env).iter() {
        if let Some(m) = get_member(env, &a) {
            if m.status == MemberStatus::Active {
                out.push_back(a);
            }
        }
    }
    out
}

fn ensure_active_fund(env: &Env) -> Result<(), Error> {
    let s: FundStatus = env
        .storage()
        .instance()
        .get(&DataKey::Status)
        .ok_or(Error::NotInitialized)?;
    if s != FundStatus::Active {
        return Err(Error::FundDissolved);
    }
    Ok(())
}

fn sac_balance(env: &Env, asset: &Address) -> i128 {
    token::Client::new(env, asset).balance(&env.current_contract_address())
}

fn accounted(t: &Totals) -> i128 {
    t.fund_balance
        .checked_add(t.reserved)
        .and_then(|x| x.checked_add(t.claimable))
        .and_then(|x| x.checked_add(t.liabilities))
        .expect("overflow")
}

/// Invariant I1/I2: the SAC balance covers every accounted category and no category is negative.
fn assert_solvent(env: &Env, asset: &Address) -> Result<(), Error> {
    let t = totals(env);
    if t.fund_balance < 0 || t.reserved < 0 || t.claimable < 0 || t.liabilities < 0 {
        return Err(Error::Insolvent);
    }
    if sac_balance(env, asset) < accounted(&t) {
        return Err(Error::Insolvent);
    }
    Ok(())
}

fn majority(e: u32) -> u32 {
    e / 2 + 1
}

fn two_thirds(e: u32) -> u32 {
    (2 * e + 2) / 3
}

fn emit<D: soroban_sdk::IntoVal<Env, soroban_sdk::Val>>(env: &Env, name: &str, data: D) {
    env.events().publish((Symbol::new(env, name),), data);
}

fn current_period(env: &Env, fc: &FixedContribution) -> u64 {
    let start: u64 = env.storage().instance().get(&DataKey::StartedAt).unwrap_or(0);
    (env.ledger().timestamp() - start) / fc.period_secs
}

fn fixed(cfg: &FundConfig) -> Result<FixedContribution, Error> {
    match &cfg.contribution {
        Contribution::Fixed(f) => Ok(f.clone()),
        Contribution::Open => Err(Error::NotFixedContribution),
    }
}

fn validate(cfg: &FundConfig) -> Result<(), Error> {
    if cfg.max_members < MIN_MEMBERS || cfg.max_members > MAX_MEMBERS {
        return Err(Error::InvalidMaxMembers);
    }
    if let Contribution::Fixed(f) = &cfg.contribution {
        if f.amount <= 0 || f.period_secs == 0 {
            return Err(Error::InvalidContribution);
        }
    }
    match cfg.module {
        DisbursementModule::QuorumRequests => {
            // requester and beneficiary are excluded from each vote (SPEC §7, COMPATIBILITY.md)
            if cfg.quorum_m < 1 || cfg.quorum_m > cfg.max_members.saturating_sub(2) {
                return Err(Error::InvalidQuorum);
            }
            let r = &cfg.request;
            if r.cap <= 0 || r.vote_secs == 0 || r.exec_secs < 3_600 {
                return Err(Error::InvalidRequestConfig);
            }
        }
        DisbursementModule::Rotation => {
            if cfg.contribution == Contribution::Open || cfg.admission == Admission::Open {
                return Err(Error::IncompatibleModules);
            }
        }
        DisbursementModule::Goal => {}
    }
    Ok(())
}

fn apply(env: &Env, p: &Proposal) -> Result<(), Error> {
    let cfg = config(env)?;
    match &p.kind {
        ProposalKind::AddDelegate(a) => {
            let mut m = active_member(env, a).map_err(|_| Error::InvalidTarget)?;
            m.delegate = true;
            put_member(env, a, &m);
            emit(env, "delegate_added", a.clone());
        }
        ProposalKind::RemoveDelegate(a) => {
            if let Some(mut m) = get_member(env, a) {
                m.delegate = false;
                put_member(env, a, &m);
            }
            emit(env, "delegate_removed", a.clone());
        }
        ProposalKind::RemoveMember(a) => {
            // Removal never erases claimable, dues or history (I13).
            let mut m = get_member(env, a).ok_or(Error::InvalidTarget)?;
            if m.status == MemberStatus::Active || m.status == MemberStatus::Pending {
                m.status = MemberStatus::Removed;
                m.delegate = false;
                put_member(env, a, &m);
                remove_from_list(env, a);
            }
            emit(env, "member_removed", a.clone());
        }
        ProposalKind::AllocateSurplus(x) => {
            // Moves surplus into fund_balance only; never transfers tokens.
            let mut t = totals(env);
            let unallocated = (sac_balance(env, &cfg.asset) - accounted(&t)).max(0);
            let amount = (*x).min(unallocated);
            if amount <= 0 {
                return Err(Error::NoSurplus);
            }
            t.fund_balance += amount;
            put_totals(env, &t);
            assert_solvent(env, &cfg.asset)?;
            emit(env, "surplus_allocated", amount);
        }
        ProposalKind::Dissolve => dissolve(env)?,
    }
    Ok(())
}

/// SPEC §8.5: splits fund_balance pro-rata to active members' net
/// contributions; the rounding remainder goes to the largest contributor
/// (earliest joiner on ties). Equal split if nobody has contributed.
fn dissolve(env: &Env) -> Result<(), Error> {
    let cfg = config(env)?;
    let mut t = totals(env);
    if t.reserved != 0 || t.liabilities != 0 {
        return Err(Error::PendingObligations);
    }
    let members = active_members(env);
    let n = members.len() as i128;
    let pot = t.fund_balance;
    if n > 0 && pot > 0 {
        let mut total_net: i128 = 0;
        let mut best: Option<(Address, i128, u32)> = None;
        for a in members.iter() {
            let m = get_member(env, &a).unwrap();
            let net = (m.contributed - m.refunded).max(0);
            total_net += net;
            let better = match &best {
                None => true,
                Some((_, bn, bs)) => net > *bn || (net == *bn && m.joined_seq < *bs),
            };
            if better {
                best = Some((a.clone(), net, m.joined_seq));
            }
        }
        let mut distributed: i128 = 0;
        for a in members.iter() {
            let mut m = get_member(env, &a).unwrap();
            let net = (m.contributed - m.refunded).max(0);
            let share = if total_net > 0 {
                pot.checked_mul(net).expect("overflow") / total_net
            } else {
                pot / n
            };
            m.claimable += share;
            distributed += share;
            put_member(env, &a, &m);
        }
        let remainder = pot - distributed;
        if remainder > 0 {
            let (who, _, _) = best.unwrap();
            let mut m = get_member(env, &who).unwrap();
            m.claimable += remainder;
            put_member(env, &who, &m);
        }
        t.claimable += pot;
        t.fund_balance = 0;
        put_totals(env, &t);
    }
    env.storage().instance().set(&DataKey::Status, &FundStatus::Dissolved);
    assert_solvent(env, &cfg.asset)?;
    emit(env, "dissolved", pot);
    Ok(())
}

// ---------------------------------------------------------------- contract

#[contractimpl]
impl CuotitaFund {
    /// One-time setup. The organizer becomes the first active member but gets no
    /// special rights over assets and can never be a delegate.
    pub fn initialize(env: Env, organizer: Address, config: FundConfig) -> Result<(), Error> {
        organizer.require_auth();
        if env.storage().instance().has(&DataKey::Config) {
            return Err(Error::AlreadyInitialized);
        }
        validate(&config)?;
        let s = env.storage().instance();
        s.set(&DataKey::Config, &config);
        s.set(&DataKey::Organizer, &organizer);
        s.set(&DataKey::Status, &FundStatus::Active);
        s.set(&DataKey::Totals, &Totals::default());
        s.set(&DataKey::StartedAt, &env.ledger().timestamp());
        s.set(&DataKey::MemberSeq, &1u32);
        s.set(&DataKey::ProposalSeq, &0u32);
        let mut list = Vec::new(&env);
        list.push_back(organizer.clone());
        s.set(&DataKey::MemberList, &list);
        put_member(
            &env,
            &organizer,
            &Member {
                status: MemberStatus::Active,
                delegate: false,
                contributed: 0,
                refunded: 0,
                claimable: 0,
                dues: 0,
                joined_seq: 0,
                joined_at: env.ledger().timestamp(),
            },
        );
        bump_instance(&env);
        emit(&env, "fund_created", organizer);
        Ok(())
    }

    // ------------------------------------------------------------ membership

    pub fn join(env: Env, who: Address) -> Result<MemberStatus, Error> {
        who.require_auth();
        ensure_active_fund(&env)?;
        let cfg = config(&env)?;
        let existing = get_member(&env, &who);
        if let Some(m) = &existing {
            if m.status == MemberStatus::Active || m.status == MemberStatus::Pending {
                return Err(Error::AlreadyMember);
            }
        }
        let mut list = member_list(&env);
        if list.len() >= cfg.max_members {
            return Err(Error::MembersFull);
        }
        let status = match cfg.admission {
            Admission::Open => MemberStatus::Active,
            Admission::Approval => MemberStatus::Pending,
        };
        let seq: u32 = env.storage().instance().get(&DataKey::MemberSeq).unwrap();
        env.storage().instance().set(&DataKey::MemberSeq, &(seq + 1));
        // Re-joining keeps financial history (claimable, dues, contributed).
        let m = match existing {
            Some(mut m) => {
                m.status = status;
                m.delegate = false;
                m.joined_seq = seq;
                m.joined_at = env.ledger().timestamp();
                m
            }
            None => Member {
                status,
                delegate: false,
                contributed: 0,
                refunded: 0,
                claimable: 0,
                dues: 0,
                joined_seq: seq,
                joined_at: env.ledger().timestamp(),
            },
        };
        put_member(&env, &who, &m);
        list.push_back(who.clone());
        env.storage().instance().set(&DataKey::MemberList, &list);
        bump_instance(&env);
        emit(&env, "member_joined", (who, status));
        Ok(status)
    }

    /// With `Approval` admission: the organizer approves until a delegate exists,
    /// then any delegate may approve.
    pub fn approve_member(env: Env, approver: Address, who: Address) -> Result<(), Error> {
        approver.require_auth();
        ensure_active_fund(&env)?;
        let organizer: Address = env.storage().instance().get(&DataKey::Organizer).unwrap();
        let has_delegates = Self::get_delegates(env.clone()).len() > 0;
        let allowed = if has_delegates {
            matches!(get_member(&env, &approver), Some(m) if m.status == MemberStatus::Active && m.delegate)
        } else {
            approver == organizer
        };
        if !allowed {
            return Err(Error::NotApprover);
        }
        let mut m = get_member(&env, &who).ok_or(Error::NotPending)?;
        if m.status != MemberStatus::Pending {
            return Err(Error::NotPending);
        }
        m.status = MemberStatus::Active;
        m.joined_at = env.ledger().timestamp();
        put_member(&env, &who, &m);
        emit(&env, "member_approved", who);
        Ok(())
    }

    /// Leaving keeps the member's claimable balance, dues and history.
    pub fn leave(env: Env, who: Address) -> Result<(), Error> {
        who.require_auth();
        let mut m = get_member(&env, &who).ok_or(Error::NotMember)?;
        if m.status != MemberStatus::Active && m.status != MemberStatus::Pending {
            return Err(Error::NotMember);
        }
        m.status = MemberStatus::Left;
        m.delegate = false;
        put_member(&env, &who, &m);
        remove_from_list(&env, &who);
        emit(&env, "member_left", who);
        Ok(())
    }

    // ------------------------------------------------------------ contributions

    /// Authorized deposit of the configured asset. With fixed contributions the
    /// amount must equal the configured amount, once per period.
    pub fn deposit(env: Env, who: Address, amount: i128) -> Result<(), Error> {
        who.require_auth();
        ensure_active_fund(&env)?;
        let cfg = config(&env)?;
        let mut m = active_member(&env, &who)?;
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        if let Contribution::Fixed(f) = &cfg.contribution {
            if amount != f.amount {
                return Err(Error::WrongAmountForFixed);
            }
            let period = current_period(&env, f);
            let key = DataKey::Paid(who.clone(), period);
            if env.storage().persistent().has(&key) {
                return Err(Error::AlreadyPaidPeriod);
            }
            env.storage().persistent().set(&key, &true);
            env.storage()
                .persistent()
                .extend_ttl(&key, ENTRY_THRESHOLD, ENTRY_BUMP);
        }
        token::Client::new(&env, &cfg.asset).transfer(&who, &env.current_contract_address(), &amount);
        m.contributed = m.contributed.checked_add(amount).expect("overflow");
        put_member(&env, &who, &m);
        let mut t = totals(&env);
        t.fund_balance = t.fund_balance.checked_add(amount).expect("overflow");
        put_totals(&env, &t);
        assert_solvent(&env, &cfg.asset)?;
        bump_instance(&env);
        emit(&env, "deposit", (who, amount));
        Ok(())
    }

    /// Permissionless: records a missed fixed contribution as dues once the
    /// period and its grace window are over. No penalty is applied.
    pub fn record_missed(env: Env, who: Address, period: u64) -> Result<(), Error> {
        let cfg = config(&env)?;
        let f = fixed(&cfg)?;
        let start: u64 = env.storage().instance().get(&DataKey::StartedAt).unwrap();
        let period_start = start + period * f.period_secs;
        let deadline = period_start + f.period_secs + f.grace_secs;
        if env.ledger().timestamp() < deadline {
            return Err(Error::PeriodNotOver);
        }
        let mut m = active_member(&env, &who)?;
        if m.joined_at > period_start {
            return Err(Error::NotLiableForPeriod);
        }
        if env.storage().persistent().has(&DataKey::Paid(who.clone(), period)) {
            return Err(Error::AlreadyPaidPeriod);
        }
        let key = DataKey::Missed(who.clone(), period);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyRecorded);
        }
        env.storage().persistent().set(&key, &true);
        m.dues = m.dues.checked_add(f.amount).expect("overflow");
        put_member(&env, &who, &m);
        emit(&env, "contribution_missed", (who, period));
        Ok(())
    }

    /// Pays outstanding dues (up to the amount owed).
    pub fn pay_dues(env: Env, who: Address, amount: i128) -> Result<(), Error> {
        who.require_auth();
        ensure_active_fund(&env)?;
        let cfg = config(&env)?;
        let mut m = active_member(&env, &who)?;
        if m.dues == 0 {
            return Err(Error::NoDues);
        }
        if amount <= 0 || amount > m.dues {
            return Err(Error::InvalidAmount);
        }
        token::Client::new(&env, &cfg.asset).transfer(&who, &env.current_contract_address(), &amount);
        m.dues -= amount;
        m.contributed = m.contributed.checked_add(amount).expect("overflow");
        put_member(&env, &who, &m);
        let mut t = totals(&env);
        t.fund_balance = t.fund_balance.checked_add(amount).expect("overflow");
        put_totals(&env, &t);
        assert_solvent(&env, &cfg.asset)?;
        emit(&env, "dues_paid", (who, amount));
        Ok(())
    }

    // ------------------------------------------------------------ withdrawals

    /// Pull-based: transfers the caller's whole claimable balance to the caller.
    /// Works for former and removed members too.
    pub fn withdraw(env: Env, who: Address) -> Result<i128, Error> {
        who.require_auth();
        let cfg = config(&env)?;
        let mut m = get_member(&env, &who).ok_or(Error::NotMember)?;
        let amount = m.claimable;
        if amount <= 0 {
            return Err(Error::NothingToWithdraw);
        }
        m.claimable = 0;
        m.refunded = m.refunded.checked_add(amount).expect("overflow");
        put_member(&env, &who, &m);
        let mut t = totals(&env);
        t.claimable -= amount;
        put_totals(&env, &t);
        token::Client::new(&env, &cfg.asset).transfer(&env.current_contract_address(), &who, &amount);
        assert_solvent(&env, &cfg.asset)?;
        emit(&env, "withdrawal", (who, amount));
        Ok(amount)
    }

    // ------------------------------------------------------------ governance

    pub fn propose(env: Env, proposer: Address, kind: ProposalKind) -> Result<u32, Error> {
        proposer.require_auth();
        ensure_active_fund(&env)?;
        active_member(&env, &proposer)?;
        let organizer: Address = env.storage().instance().get(&DataKey::Organizer).unwrap();

        // Validate the target and build the exclusion.
        let mut excluded: Option<Address> = None;
        match &kind {
            ProposalKind::AddDelegate(a) => {
                if *a == organizer {
                    return Err(Error::OrganizerCannotBeDelegate);
                }
                let m = active_member(&env, a).map_err(|_| Error::InvalidTarget)?;
                if m.delegate {
                    return Err(Error::AlreadyDelegate);
                }
            }
            ProposalKind::RemoveDelegate(a) => {
                let m = active_member(&env, a).map_err(|_| Error::InvalidTarget)?;
                if !m.delegate {
                    return Err(Error::NotDelegate);
                }
            }
            ProposalKind::RemoveMember(a) => {
                active_member(&env, a).map_err(|_| Error::InvalidTarget)?;
                excluded = Some(a.clone());
            }
            ProposalKind::AllocateSurplus(x) => {
                if *x <= 0 {
                    return Err(Error::InvalidAmount);
                }
            }
            ProposalKind::Dissolve => {}
        }

        // Snapshot eligible voters after exclusions (SPEC §7 rules 1–3).
        let mut eligible = Vec::new(&env);
        for a in active_members(&env).iter() {
            if Some(a.clone()) != excluded {
                eligible.push_back(a);
            }
        }
        let e = eligible.len();
        if e == 0 {
            return Err(Error::NoEligibleVoters);
        }
        let threshold = match &kind {
            ProposalKind::RemoveMember(_) | ProposalKind::Dissolve => two_thirds(e),
            _ => majority(e),
        };
        if threshold > e {
            return Err(Error::NoEligibleVoters);
        }

        let id: u32 = env.storage().instance().get(&DataKey::ProposalSeq).unwrap();
        env.storage().instance().set(&DataKey::ProposalSeq, &(id + 1));
        let p = Proposal {
            id,
            proposer,
            kind,
            eligible,
            threshold,
            approvals: 0,
            rejections: 0,
            created_at: env.ledger().timestamp(),
            status: ProposalStatus::Open,
        };
        let key = DataKey::Proposal(id);
        env.storage().persistent().set(&key, &p);
        env.storage()
            .persistent()
            .extend_ttl(&key, ENTRY_THRESHOLD, ENTRY_BUMP);
        bump_instance(&env);
        emit(&env, "proposal_created", (id, threshold));
        Ok(id)
    }

    pub fn vote(env: Env, voter: Address, id: u32, approve: bool) -> Result<ProposalStatus, Error> {
        voter.require_auth();
        ensure_active_fund(&env)?;
        let key = DataKey::Proposal(id);
        let mut p: Proposal = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(Error::ProposalNotFound)?;
        if p.status != ProposalStatus::Open {
            return Err(Error::ProposalClosed);
        }
        if env.ledger().timestamp() > p.created_at + PROPOSAL_TTL_SECS {
            return Err(Error::ProposalClosed);
        }
        if !p.eligible.contains(&voter) {
            return Err(Error::NotEligible);
        }
        let vkey = DataKey::Vote(id, voter.clone());
        if env.storage().persistent().has(&vkey) {
            return Err(Error::AlreadyVoted);
        }
        env.storage().persistent().set(&vkey, &approve);
        if approve {
            p.approvals += 1;
        } else {
            p.rejections += 1;
        }
        emit(&env, "vote_cast", (id, voter, approve));

        let e = p.eligible.len();
        let remaining = e - p.approvals - p.rejections;
        if p.approvals >= p.threshold {
            p.status = ProposalStatus::Approved;
            env.storage().persistent().set(&key, &p);
            apply(&env, &p)?;
            emit(&env, "proposal_approved", id);
        } else if p.approvals + remaining < p.threshold {
            p.status = ProposalStatus::Rejected;
            env.storage().persistent().set(&key, &p);
            emit(&env, "proposal_rejected", id);
        } else {
            env.storage().persistent().set(&key, &p);
        }
        Ok(p.status)
    }

    /// Permissionless, after the proposal window.
    pub fn expire_proposal(env: Env, id: u32) -> Result<(), Error> {
        let key = DataKey::Proposal(id);
        let mut p: Proposal = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(Error::ProposalNotFound)?;
        if p.status != ProposalStatus::Open {
            return Err(Error::ProposalClosed);
        }
        if env.ledger().timestamp() <= p.created_at + PROPOSAL_TTL_SECS {
            return Err(Error::ProposalNotExpired);
        }
        p.status = ProposalStatus::Expired;
        env.storage().persistent().set(&key, &p);
        emit(&env, "proposal_expired", id);
        Ok(())
    }

    // ------------------------------------------------------------ quorum requests (SPEC §8.1)

    pub fn submit_request(
        env: Env,
        requester: Address,
        amount: i128,
        recipient: Address,
        memo_hash: BytesN<32>,
    ) -> Result<u32, Error> {
        requests::submit(&env, requester, amount, recipient, memo_hash)
    }

    pub fn vote_request(env: Env, voter: Address, id: u32, approve: bool) -> Result<RequestStatus, Error> {
        requests::vote(&env, voter, id, approve)
    }

    /// Permissionless: reserve a request that reached quorum once funds are available.
    pub fn reserve_request(env: Env, id: u32) -> Result<(), Error> {
        requests::reserve(&env, id)
    }

    /// Permissionless: pay an approved request to its stored recipient.
    pub fn execute_request(env: Env, id: u32) -> Result<(), Error> {
        requests::execute(&env, id)
    }

    /// Permissionless: close a stale request and release its reservation.
    pub fn expire_request(env: Env, id: u32) -> Result<RequestStatus, Error> {
        requests::expire(&env, id)
    }

    pub fn get_request(env: Env, id: u32) -> Option<Request> {
        requests::get(&env, id)
    }

    // ------------------------------------------------------------ maintenance

    /// Permissionless TTL extension for the instance and the given members' entries.
    pub fn extend_ttl(env: Env, members: Vec<Address>) {
        bump_instance(&env);
        for a in members.iter() {
            let key = DataKey::Member(a);
            if env.storage().persistent().has(&key) {
                env.storage()
                    .persistent()
                    .extend_ttl(&key, ENTRY_THRESHOLD, ENTRY_BUMP);
            }
        }
    }

    // ------------------------------------------------------------ reads

    pub fn get_config(env: Env) -> Result<FundConfig, Error> {
        config(&env)
    }

    pub fn get_status(env: Env) -> Result<FundStatus, Error> {
        env.storage()
            .instance()
            .get(&DataKey::Status)
            .ok_or(Error::NotInitialized)
    }

    pub fn get_accounting(env: Env) -> Result<Accounting, Error> {
        let cfg = config(&env)?;
        let t = totals(&env);
        let sac = sac_balance(&env, &cfg.asset);
        let unallocated = (sac - accounted(&t)).max(0);
        let spendable = (sac - t.reserved - t.claimable - t.liabilities - unallocated).max(0);
        Ok(Accounting {
            sac_balance: sac,
            fund_balance: t.fund_balance,
            reserved: t.reserved,
            claimable: t.claimable,
            liabilities: t.liabilities,
            unallocated,
            spendable,
        })
    }

    pub fn get_member(env: Env, who: Address) -> Option<Member> {
        get_member(&env, &who)
    }

    pub fn get_members(env: Env) -> Vec<Address> {
        member_list(&env)
    }

    pub fn get_delegates(env: Env) -> Vec<Address> {
        let mut out = Vec::new(&env);
        for a in member_list(&env).iter() {
            if let Some(m) = get_member(&env, &a) {
                if m.status == MemberStatus::Active && m.delegate {
                    out.push_back(a);
                }
            }
        }
        out
    }

    pub fn get_proposal(env: Env, id: u32) -> Option<Proposal> {
        env.storage().persistent().get(&DataKey::Proposal(id))
    }
}
