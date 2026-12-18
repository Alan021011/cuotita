//! Quorum-requests disbursement module (SPEC §8.1).
//!
//! Submitted ──approvals ≥ m──▶ Approved ──execute──▶ Executed
//!     │  (reserve when funds allow)  │
//!     │ unreachable / vote_secs      │ exec_secs elapsed
//!     ▼                              ▼
//!  Rejected / Expired              Lapsed (reservation released)

use soroban_sdk::{token, Address, BytesN, Env, Vec};

use crate::types::*;
use crate::{
    active_member, active_members, assert_solvent, config, emit, ensure_active_fund, get_member,
    put_totals, totals, ENTRY_BUMP, ENTRY_THRESHOLD,
};

fn load(env: &Env, id: u32) -> Result<Request, Error> {
    env.storage()
        .persistent()
        .get(&DataKey::Request(id))
        .ok_or(Error::RequestNotFound)
}

fn save(env: &Env, r: &Request) {
    let key = DataKey::Request(r.id);
    env.storage().persistent().set(&key, r);
    env.storage()
        .persistent()
        .extend_ttl(&key, ENTRY_THRESHOLD, ENTRY_BUMP);
}

fn module_config(env: &Env) -> Result<FundConfig, Error> {
    let cfg = config(env)?;
    if cfg.module != DisbursementModule::QuorumRequests {
        return Err(Error::WrongModule);
    }
    Ok(cfg)
}

fn voting_body(env: &Env, cfg: &FundConfig) -> Vec<Address> {
    match cfg.voting_body {
        VotingBody::AllMembers => active_members(env),
        VotingBody::Delegates => {
            let mut out = Vec::new(env);
            for a in active_members(env).iter() {
                if get_member(env, &a).map(|m| m.delegate).unwrap_or(false) {
                    out.push_back(a);
                }
            }
            out
        }
    }
}

/// Moves the amount from fund_balance to reserved if liquidity allows.
fn try_reserve_inner(env: &Env, r: &mut Request) -> bool {
    let mut t = totals(env);
    if t.fund_balance < r.amount {
        return false;
    }
    t.fund_balance -= r.amount;
    t.reserved += r.amount;
    put_totals(env, &t);
    r.status = RequestStatus::Approved;
    r.approved_at = env.ledger().timestamp();
    emit(env, "request_approved", (r.id, r.amount));
    true
}

pub fn submit(
    env: &Env,
    requester: Address,
    amount: i128,
    recipient: Address,
    memo_hash: BytesN<32>,
) -> Result<u32, Error> {
    requester.require_auth();
    ensure_active_fund(env)?;
    let cfg = module_config(env)?;
    active_member(env, &requester)?;
    if amount <= 0 {
        return Err(Error::InvalidAmount);
    }
    if amount > cfg.request.cap {
        return Err(Error::AmountOverCap);
    }
    // Snapshot the voting body, excluding the requester and the recipient.
    let mut eligible = Vec::new(env);
    for a in voting_body(env, &cfg).iter() {
        if a != requester && a != recipient {
            eligible.push_back(a);
        }
    }
    let e = eligible.len();
    if e == 0 || cfg.quorum_m > e {
        return Err(Error::NoEligibleVoters);
    }
    let id: u32 = env.storage().instance().get(&DataKey::RequestSeq).unwrap_or(0);
    env.storage().instance().set(&DataKey::RequestSeq, &(id + 1));
    let r = Request {
        id,
        requester: requester.clone(),
        recipient,
        amount,
        memo_hash,
        eligible,
        approvals: 0,
        rejections: 0,
        created_at: env.ledger().timestamp(),
        quorum_reached: false,
        approved_at: 0,
        status: RequestStatus::Submitted,
    };
    save(env, &r);
    emit(env, "request_submitted", (id, requester, amount));
    Ok(id)
}

pub fn vote(env: &Env, voter: Address, id: u32, approve: bool) -> Result<RequestStatus, Error> {
    voter.require_auth();
    ensure_active_fund(env)?;
    let cfg = module_config(env)?;
    let mut r = load(env, id)?;
    if r.status != RequestStatus::Submitted || r.quorum_reached {
        return Err(Error::RequestClosed);
    }
    if env.ledger().timestamp() > r.created_at + cfg.request.vote_secs {
        return Err(Error::RequestClosed);
    }
    if !r.eligible.contains(&voter) {
        return Err(Error::NotEligible);
    }
    let vkey = DataKey::RequestVote(id, voter.clone());
    if env.storage().persistent().has(&vkey) {
        return Err(Error::AlreadyVoted);
    }
    env.storage().persistent().set(&vkey, &approve);
    if approve {
        r.approvals += 1;
    } else {
        r.rejections += 1;
    }
    emit(env, "request_vote", (id, voter, approve));

    let remaining = r.eligible.len() - r.approvals - r.rejections;
    if r.approvals >= cfg.quorum_m {
        r.quorum_reached = true;
        try_reserve_inner(env, &mut r);
    } else if r.approvals + remaining < cfg.quorum_m {
        r.status = RequestStatus::Rejected;
        emit(env, "request_rejected", id);
    }
    save(env, &r);
    assert_solvent(env, &cfg.asset)?;
    Ok(r.status)
}

/// Permissionless: reserves an approved-pending-funds request once liquidity exists,
/// within the voting window.
pub fn reserve(env: &Env, id: u32) -> Result<(), Error> {
    ensure_active_fund(env)?;
    let cfg = module_config(env)?;
    let mut r = load(env, id)?;
    if r.status != RequestStatus::Submitted || !r.quorum_reached {
        return Err(Error::RequestClosed);
    }
    if env.ledger().timestamp() > r.created_at + cfg.request.vote_secs {
        return Err(Error::RequestClosed);
    }
    if !try_reserve_inner(env, &mut r) {
        return Err(Error::InsufficientFunds);
    }
    save(env, &r);
    assert_solvent(env, &cfg.asset)?;
    Ok(())
}

/// Permissionless: pays the stored amount to the stored recipient.
pub fn execute(env: &Env, id: u32) -> Result<(), Error> {
    let cfg = module_config(env)?;
    let mut r = load(env, id)?;
    if r.status != RequestStatus::Approved {
        return Err(Error::RequestClosed);
    }
    if env.ledger().timestamp() > r.approved_at + cfg.request.exec_secs {
        return Err(Error::ExecutionWindowClosed);
    }
    r.status = RequestStatus::Executed;
    save(env, &r);
    let mut t = totals(env);
    t.reserved -= r.amount;
    put_totals(env, &t);
    token::Client::new(env, &cfg.asset).transfer(
        &env.current_contract_address(),
        &r.recipient,
        &r.amount,
    );
    assert_solvent(env, &cfg.asset)?;
    emit(env, "request_executed", (id, r.recipient.clone(), r.amount));
    Ok(())
}

/// Permissionless: closes a stale request and releases any reservation.
pub fn expire(env: &Env, id: u32) -> Result<RequestStatus, Error> {
    let cfg = module_config(env)?;
    let mut r = load(env, id)?;
    let now = env.ledger().timestamp();
    match r.status {
        RequestStatus::Submitted if now > r.created_at + cfg.request.vote_secs => {
            r.status = RequestStatus::Expired;
        }
        RequestStatus::Approved if now > r.approved_at + cfg.request.exec_secs => {
            let mut t = totals(env);
            t.reserved -= r.amount;
            t.fund_balance += r.amount;
            put_totals(env, &t);
            r.status = RequestStatus::Lapsed;
        }
        RequestStatus::Submitted | RequestStatus::Approved => return Err(Error::NotYetExpirable),
        _ => return Err(Error::RequestClosed),
    }
    save(env, &r);
    assert_solvent(env, &cfg.asset)?;
    emit(env, "request_expired", (id, r.status));
    Ok(r.status)
}

pub fn get(env: &Env, id: u32) -> Option<Request> {
    env.storage().persistent().get(&DataKey::Request(id))
}
