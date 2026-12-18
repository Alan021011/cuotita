#![cfg(test)]
extern crate std;

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    token::{StellarAssetClient, TokenClient},
    Address, Env, Vec,
};

const DAY: u64 = 24 * 60 * 60;

struct T {
    env: Env,
    fund_id: Address,
    asset: Address,
    organizer: Address,
}

fn cfg(_env: &Env, asset: &Address, admission: Admission, contribution: Contribution) -> FundConfig {
    FundConfig {
        asset: asset.clone(),
        admission,
        max_members: 10,
        contribution,
        voting_body: VotingBody::AllMembers,
        module: DisbursementModule::QuorumRequests,
        quorum_m: 2,
        request: RequestConfig { cap: 500, vote_secs: 3 * DAY, exec_secs: 2 * DAY },
    }
}

fn setup_with(admission: Admission, contribution: Contribution) -> T {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000_000);
    let asset = env.register_stellar_asset_contract_v2(Address::generate(&env)).address();
    let fund_id = env.register(CuotitaFund, ());
    let organizer = Address::generate(&env);
    CuotitaFundClient::new(&env, &fund_id).initialize(&organizer, &cfg(&env, &asset, admission, contribution));
    T { env, fund_id, asset, organizer }
}

fn setup() -> T {
    setup_with(Admission::Open, Contribution::Open)
}

impl T {
    fn fund(&self) -> CuotitaFundClient<'_> {
        CuotitaFundClient::new(&self.env, &self.fund_id)
    }
    fn token(&self) -> TokenClient<'_> {
        TokenClient::new(&self.env, &self.asset)
    }
    fn sac(&self) -> StellarAssetClient<'_> {
        StellarAssetClient::new(&self.env, &self.asset)
    }
    fn member(&self, funds: i128) -> Address {
        let a = Address::generate(&self.env);
        self.sac().mint(&a, &funds);
        self.fund().join(&a);
        a
    }
    fn check_invariants(&self) {
        let acc = self.fund().get_accounting();
        // I1, I2
        assert!(acc.sac_balance >= acc.fund_balance + acc.reserved + acc.claimable + acc.liabilities);
        for v in [acc.fund_balance, acc.reserved, acc.claimable, acc.liabilities, acc.unallocated, acc.spendable] {
            assert!(v >= 0);
        }
        // I4 over current members
        let mut sum = 0;
        for a in self.fund().get_members().iter() {
            sum += self.fund().get_member(&a).unwrap().claimable;
        }
        assert!(sum <= acc.claimable);
    }
    fn pass(&self, kind: ProposalKind, voters: &[&Address]) -> u32 {
        let id = self.fund().propose(voters[0], &kind);
        for v in voters {
            if self.fund().get_proposal(&id).unwrap().status == ProposalStatus::Open {
                self.fund().vote(v, &id, &true);
            }
        }
        id
    }
}

// ------------------------------------------------------------------ config

#[test]
fn initialize_twice_fails() {
    let t = setup();
    let c = t.fund().get_config();
    assert_eq!(t.fund().try_initialize(&t.organizer, &c), Err(Ok(Error::AlreadyInitialized)));
}

#[test]
fn invalid_configs_are_rejected() {
    let env = Env::default();
    env.mock_all_auths();
    let asset = env.register_stellar_asset_contract_v2(Address::generate(&env)).address();
    let org = Address::generate(&env);
    let mk = || CuotitaFundClient::new(&env, &env.register(CuotitaFund, ()));

    let mut c = cfg(&env, &asset, Admission::Open, Contribution::Open);
    c.max_members = 1;
    assert_eq!(mk().try_initialize(&org, &c), Err(Ok(Error::InvalidMaxMembers)));
    c.max_members = 51;
    assert_eq!(mk().try_initialize(&org, &c), Err(Ok(Error::InvalidMaxMembers)));

    let mut c = cfg(&env, &asset, Admission::Open, Contribution::Open);
    c.quorum_m = 0;
    assert_eq!(mk().try_initialize(&org, &c), Err(Ok(Error::InvalidQuorum)));
    c.quorum_m = 9; // > max_members - 2
    assert_eq!(mk().try_initialize(&org, &c), Err(Ok(Error::InvalidQuorum)));

    let mut c = cfg(&env, &asset, Admission::Approval, Contribution::Open);
    c.module = DisbursementModule::Rotation;
    assert_eq!(mk().try_initialize(&org, &c), Err(Ok(Error::IncompatibleModules)));

    let c = cfg(
        &env,
        &asset,
        Admission::Open,
        Contribution::Fixed(FixedContribution { amount: 0, period_secs: DAY, grace_secs: 0 }),
    );
    assert_eq!(mk().try_initialize(&org, &c), Err(Ok(Error::InvalidContribution)));
}

// ------------------------------------------------------------------ membership

#[test]
fn approval_admission_requires_organizer_then_delegates() {
    let t = setup_with(Admission::Approval, Contribution::Open);
    let a = Address::generate(&t.env);
    let stranger = Address::generate(&t.env);
    assert_eq!(t.fund().join(&a), MemberStatus::Pending);
    assert_eq!(t.fund().try_deposit(&a, &10), Err(Ok(Error::NotMember)));
    assert_eq!(t.fund().try_approve_member(&stranger, &a), Err(Ok(Error::NotApprover)));
    t.fund().approve_member(&t.organizer, &a);
    assert_eq!(t.fund().get_member(&a).unwrap().status, MemberStatus::Active);
}

#[test]
fn members_cap_is_enforced() {
    let t = setup();
    for _ in 0..9 {
        t.member(0);
    }
    let extra = Address::generate(&t.env);
    assert_eq!(t.fund().try_join(&extra), Err(Ok(Error::MembersFull)));
}

#[test]
fn organizer_cannot_be_delegate() {
    let t = setup();
    let a = t.member(0);
    assert_eq!(
        t.fund().try_propose(&a, &ProposalKind::AddDelegate(t.organizer.clone())),
        Err(Ok(Error::OrganizerCannotBeDelegate))
    );
}

// ------------------------------------------------------------------ accounting

#[test]
fn deposits_update_accounting() {
    let t = setup();
    let a = t.member(1_000);
    t.fund().deposit(&a, &400);
    let acc = t.fund().get_accounting();
    assert_eq!(acc.sac_balance, 400);
    assert_eq!(acc.fund_balance, 400);
    assert_eq!(acc.spendable, 400);
    assert_eq!(t.fund().get_member(&a).unwrap().contributed, 400);
    t.check_invariants();
}

#[test]
fn non_members_and_bad_amounts_cannot_deposit() {
    let t = setup();
    let outsider = Address::generate(&t.env);
    t.sac().mint(&outsider, &100);
    assert_eq!(t.fund().try_deposit(&outsider, &100), Err(Ok(Error::NotMember)));
    let a = t.member(100);
    assert_eq!(t.fund().try_deposit(&a, &0), Err(Ok(Error::InvalidAmount)));
    assert_eq!(t.fund().try_deposit(&a, &-5), Err(Ok(Error::InvalidAmount)));
}

#[test]
fn direct_transfer_is_unallocated_and_not_spendable() {
    // I5 / T7
    let t = setup();
    let a = t.member(1_000);
    t.fund().deposit(&a, &100);
    t.token().transfer(&a, &t.fund_id, &250);
    let acc = t.fund().get_accounting();
    assert_eq!(acc.sac_balance, 350);
    assert_eq!(acc.unallocated, 250);
    assert_eq!(acc.spendable, 100);
    assert_eq!(t.fund().get_member(&a).unwrap().contributed, 100);
    t.check_invariants();
}

#[test]
fn surplus_allocation_requires_governance_and_only_moves_accounting() {
    let t = setup();
    let a = t.member(1_000);
    let b = t.member(0);
    t.fund().deposit(&a, &100);
    t.token().transfer(&a, &t.fund_id, &250);
    let before = t.token().balance(&t.fund_id);
    // E = 3 → majority 2
    t.pass(ProposalKind::AllocateSurplus(1_000), &[&a, &b]);
    let acc = t.fund().get_accounting();
    assert_eq!(acc.unallocated, 0);
    assert_eq!(acc.fund_balance, 350); // capped at the real surplus
    assert_eq!(t.token().balance(&t.fund_id), before); // no tokens moved
    t.check_invariants();
}

// ------------------------------------------------------------------ fixed contributions

fn fixed_setup() -> T {
    setup_with(
        Admission::Open,
        Contribution::Fixed(FixedContribution { amount: 50, period_secs: 30 * DAY, grace_secs: 3 * DAY }),
    )
}

#[test]
fn fixed_contribution_once_per_period_with_exact_amount() {
    let t = fixed_setup();
    let a = t.member(1_000);
    assert_eq!(t.fund().try_deposit(&a, &40), Err(Ok(Error::WrongAmountForFixed)));
    t.fund().deposit(&a, &50);
    assert_eq!(t.fund().try_deposit(&a, &50), Err(Ok(Error::AlreadyPaidPeriod)));
    t.env.ledger().set_timestamp(1_000_000 + 30 * DAY);
    t.fund().deposit(&a, &50);
    assert_eq!(t.fund().get_member(&a).unwrap().contributed, 100);
}

#[test]
fn missed_contribution_becomes_dues_without_penalty() {
    let t = fixed_setup();
    let a = t.member(1_000);
    // Too early: period 0 + grace not over.
    assert_eq!(t.fund().try_record_missed(&a, &0), Err(Ok(Error::PeriodNotOver)));
    t.env.ledger().set_timestamp(1_000_000 + 33 * DAY);
    t.fund().record_missed(&a, &0);
    assert_eq!(t.fund().try_record_missed(&a, &0), Err(Ok(Error::AlreadyRecorded)));
    let m = t.fund().get_member(&a).unwrap();
    assert_eq!(m.dues, 50);
    // Dues are not assets.
    assert_eq!(t.fund().get_accounting().fund_balance, 0);
    t.fund().pay_dues(&a, &50);
    assert_eq!(t.fund().get_member(&a).unwrap().dues, 0);
    assert_eq!(t.fund().get_accounting().fund_balance, 50);
    t.check_invariants();
}

#[test]
fn paid_period_cannot_be_recorded_as_missed() {
    let t = fixed_setup();
    let a = t.member(1_000);
    t.fund().deposit(&a, &50);
    t.env.ledger().set_timestamp(1_000_000 + 40 * DAY);
    assert_eq!(t.fund().try_record_missed(&a, &0), Err(Ok(Error::AlreadyPaidPeriod)));
}

// ------------------------------------------------------------------ governance

#[test]
fn delegate_added_by_majority() {
    let t = setup();
    let a = t.member(0);
    let b = t.member(0);
    let c = t.member(0);
    // E = 4 (organizer + 3) → majority 3
    let id = t.fund().propose(&a, &ProposalKind::AddDelegate(c.clone()));
    assert_eq!(t.fund().get_proposal(&id).unwrap().threshold, 3);
    t.fund().vote(&a, &id, &true);
    t.fund().vote(&b, &id, &true);
    assert!(!t.fund().get_member(&c).unwrap().delegate);
    assert_eq!(t.fund().vote(&t.organizer, &id, &true), ProposalStatus::Approved);
    assert!(t.fund().get_member(&c).unwrap().delegate);
    assert_eq!(t.fund().get_delegates().len(), 1);
}

#[test]
fn double_vote_and_ineligible_votes_fail() {
    // I8 / T4
    let t = setup();
    let a = t.member(0);
    let b = t.member(0);
    let id = t.fund().propose(&a, &ProposalKind::AddDelegate(b.clone()));
    t.fund().vote(&a, &id, &true);
    assert_eq!(t.fund().try_vote(&a, &id, &true), Err(Ok(Error::AlreadyVoted)));
    // Joined after the snapshot.
    let late = t.member(0);
    assert_eq!(t.fund().try_vote(&late, &id, &true), Err(Ok(Error::NotEligible)));
    let outsider = Address::generate(&t.env);
    assert_eq!(t.fund().try_vote(&outsider, &id, &true), Err(Ok(Error::NotEligible)));
}

#[test]
fn removal_excludes_target_and_keeps_claimable() {
    // I13 / T16
    let t = setup();
    let a = t.member(1_000);
    let b = t.member(1_000);
    let target = t.member(1_000);
    t.fund().deposit(&target, &300);
    let id = t.fund().propose(&a, &ProposalKind::RemoveMember(target.clone()));
    let p = t.fund().get_proposal(&id).unwrap();
    assert!(!p.eligible.contains(&target));
    assert_eq!(p.eligible.len(), 3);
    assert_eq!(p.threshold, 2); // ⌈2·3/3⌉
    assert_eq!(t.fund().try_vote(&target, &id, &false), Err(Ok(Error::NotEligible)));
    t.fund().vote(&a, &id, &true);
    t.fund().vote(&b, &id, &true);
    let m = t.fund().get_member(&target).unwrap();
    assert_eq!(m.status, MemberStatus::Removed);
    assert_eq!(m.contributed, 300); // history kept
    assert_eq!(t.fund().try_deposit(&target, &10), Err(Ok(Error::NotMember)));
}

#[test]
fn proposal_rejected_when_threshold_unreachable() {
    let t = setup();
    let a = t.member(0);
    let b = t.member(0);
    // E = 3 → majority 2; two rejections make it unreachable.
    let id = t.fund().propose(&a, &ProposalKind::AddDelegate(b.clone()));
    t.fund().vote(&t.organizer, &id, &false);
    assert_eq!(t.fund().vote(&a, &id, &false), ProposalStatus::Rejected);
    assert_eq!(t.fund().try_vote(&b, &id, &true), Err(Ok(Error::ProposalClosed)));
}

#[test]
fn proposals_expire_after_seven_days() {
    let t = setup();
    let a = t.member(0);
    let b = t.member(0);
    let id = t.fund().propose(&a, &ProposalKind::AddDelegate(b.clone()));
    assert_eq!(t.fund().try_expire_proposal(&id), Err(Ok(Error::ProposalNotExpired)));
    t.env.ledger().set_timestamp(1_000_000 + 7 * DAY + 1);
    assert_eq!(t.fund().try_vote(&a, &id, &true), Err(Ok(Error::ProposalClosed)));
    t.fund().expire_proposal(&id);
    assert_eq!(t.fund().get_proposal(&id).unwrap().status, ProposalStatus::Expired);
}

#[test]
fn only_active_members_can_propose() {
    let t = setup();
    let outsider = Address::generate(&t.env);
    assert_eq!(t.fund().try_propose(&outsider, &ProposalKind::Dissolve), Err(Ok(Error::NotMember)));
}

// ------------------------------------------------------------------ withdrawals & dissolution

#[test]
fn dissolution_splits_pro_rata_with_remainder_rule() {
    let t = setup();
    let a = t.member(1_000);
    let b = t.member(1_000);
    let c = t.member(1_000);
    t.fund().deposit(&a, &100);
    t.fund().deposit(&b, &100);
    t.fund().deposit(&c, &101);
    // E = 4 → ⌈8/3⌉ = 3
    t.pass(ProposalKind::Dissolve, &[&a, &b, &c]);
    assert_eq!(t.fund().get_status(), FundStatus::Dissolved);
    let ca = t.fund().get_member(&a).unwrap().claimable;
    let cb = t.fund().get_member(&b).unwrap().claimable;
    let cc = t.fund().get_member(&c).unwrap().claimable;
    assert_eq!(ca + cb + cc, 301);
    assert_eq!((ca, cb, cc), (100, 100, 101));
    let acc = t.fund().get_accounting();
    assert_eq!((acc.fund_balance, acc.reserved, acc.liabilities), (0, 0, 0)); // I14
    assert_eq!(acc.claimable, 301);
    t.check_invariants();

    // No deposits or proposals after dissolution.
    assert_eq!(t.fund().try_deposit(&a, &10), Err(Ok(Error::FundDissolved)));
    assert_eq!(t.fund().try_propose(&a, &ProposalKind::Dissolve), Err(Ok(Error::FundDissolved)));

    // Pull-based withdrawals, exactly once.
    assert_eq!(t.fund().withdraw(&c), 101);
    assert_eq!(t.token().balance(&c), 1_000);
    assert_eq!(t.fund().try_withdraw(&c), Err(Ok(Error::NothingToWithdraw)));
    t.fund().withdraw(&a);
    t.fund().withdraw(&b);
    assert_eq!(t.token().balance(&t.fund_id), 0);
    t.check_invariants();
}

#[test]
fn dissolution_remainder_goes_to_largest_contributor() {
    let t = setup();
    let a = t.member(1_000);
    let b = t.member(1_000);
    t.fund().deposit(&a, &1);
    t.fund().deposit(&b, &1);
    t.token().transfer(&a, &t.fund_id, &1);
    t.pass(ProposalKind::AllocateSurplus(1), &[&a, &b]);
    // pot 3, nets 1 and 1 → shares 1 and 1, remainder 1 → tie → earliest joiner (a)
    t.pass(ProposalKind::Dissolve, &[&a, &b, &t.organizer]);
    assert_eq!(t.fund().get_member(&a).unwrap().claimable, 2);
    assert_eq!(t.fund().get_member(&b).unwrap().claimable, 1);
    t.check_invariants();
}

#[test]
fn removed_member_still_withdraws_dissolution_share() {
    let t = setup();
    let a = t.member(1_000);
    let b = t.member(1_000);
    t.fund().deposit(&a, &100);
    t.fund().deposit(&b, &100);
    t.pass(ProposalKind::Dissolve, &[&a, &b, &t.organizer]);
    // Leaving after dissolution keeps the claimable balance.
    t.fund().leave(&b);
    assert_eq!(t.fund().withdraw(&b), 100);
}

#[test]
fn nobody_else_can_move_funds() {
    // I6 / T1: every entrypoint called by an outsider leaves the SAC balance unchanged.
    let t = setup();
    let a = t.member(1_000);
    t.fund().deposit(&a, &500);
    let outsider = Address::generate(&t.env);
    let before = t.token().balance(&t.fund_id);
    let _ = t.fund().try_withdraw(&outsider);
    let _ = t.fund().try_withdraw(&a); // no claimable yet
    let _ = t.fund().try_propose(&outsider, &ProposalKind::AllocateSurplus(500));
    let _ = t.fund().try_record_missed(&a, &0);
    let mut v = Vec::new(&t.env);
    v.push_back(outsider.clone());
    t.fund().extend_ttl(&v);
    assert_eq!(t.token().balance(&t.fund_id), before);
    t.check_invariants();
}

#[test]
fn auth_is_required() {
    let env = Env::default();
    let asset = env.register_stellar_asset_contract_v2(Address::generate(&env)).address();
    let fund = CuotitaFundClient::new(&env, &env.register(CuotitaFund, ()));
    let org = Address::generate(&env);
    // No mocked auth: initialize must fail.
    assert!(fund
        .try_initialize(&org, &cfg(&env, &asset, Admission::Open, Contribution::Open))
        .is_err());
}

// ------------------------------------------------------------------ quorum requests (SPEC §8.1)

use soroban_sdk::BytesN;

fn memo(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[7u8; 32])
}

/// Organizer + 4 funded members, 1_000 deposited. AllMembers voting, m = 2, cap 500.
fn req_setup() -> (T, [Address; 4]) {
    let t = setup();
    let a = t.member(1_000);
    let b = t.member(1_000);
    let c = t.member(1_000);
    let d = t.member(1_000);
    t.fund().deposit(&a, &1_000);
    (t, [a, b, c, d])
}

#[test]
fn request_full_lifecycle_pays_stored_recipient_once() {
    let (t, [a, b, c, _d]) = req_setup();
    let id = t.fund().submit_request(&a, &300, &a, &memo(&t.env));
    let r = t.fund().get_request(&id).unwrap();
    assert!(!r.eligible.contains(&a)); // requester and recipient excluded
    assert_eq!(r.eligible.len(), 4);
    assert_eq!(t.fund().vote_request(&b, &id, &true), RequestStatus::Submitted);
    assert_eq!(t.fund().vote_request(&c, &id, &true), RequestStatus::Approved);
    let acc = t.fund().get_accounting();
    assert_eq!((acc.fund_balance, acc.reserved, acc.spendable), (700, 300, 700));
    t.check_invariants();

    let before = t.token().balance(&a);
    t.fund().execute_request(&id); // anyone may call
    assert_eq!(t.token().balance(&a), before + 300);
    assert_eq!(t.fund().get_accounting().reserved, 0);
    assert_eq!(t.fund().try_execute_request(&id), Err(Ok(Error::RequestClosed))); // I7
    t.check_invariants();
}

#[test]
fn requester_and_beneficiary_cannot_vote() {
    let (t, [a, b, _c, _d]) = req_setup();
    let id = t.fund().submit_request(&a, &100, &b, &memo(&t.env));
    assert_eq!(t.fund().try_vote_request(&a, &id, &true), Err(Ok(Error::NotEligible)));
    assert_eq!(t.fund().try_vote_request(&b, &id, &true), Err(Ok(Error::NotEligible)));
}

#[test]
fn request_votes_are_snapshotted_and_unique() {
    let (t, [a, b, _c, _d]) = req_setup();
    let id = t.fund().submit_request(&a, &100, &a, &memo(&t.env));
    t.fund().vote_request(&b, &id, &true);
    assert_eq!(t.fund().try_vote_request(&b, &id, &true), Err(Ok(Error::AlreadyVoted)));
    let late = t.member(0);
    assert_eq!(t.fund().try_vote_request(&late, &id, &true), Err(Ok(Error::NotEligible)));
}

#[test]
fn request_amount_rules() {
    let (t, [a, _b, _c, _d]) = req_setup();
    assert_eq!(t.fund().try_submit_request(&a, &0, &a, &memo(&t.env)), Err(Ok(Error::InvalidAmount)));
    assert_eq!(t.fund().try_submit_request(&a, &501, &a, &memo(&t.env)), Err(Ok(Error::AmountOverCap)));
    let outsider = Address::generate(&t.env);
    assert_eq!(
        t.fund().try_submit_request(&outsider, &10, &outsider, &memo(&t.env)),
        Err(Ok(Error::NotMember))
    );
}

#[test]
fn request_rejected_when_quorum_unreachable() {
    let (t, [a, b, c, d]) = req_setup();
    // E = 4 (organizer, b, c, d), m = 2 → three rejections make it unreachable.
    let id = t.fund().submit_request(&a, &100, &a, &memo(&t.env));
    t.fund().vote_request(&b, &id, &false);
    t.fund().vote_request(&c, &id, &false);
    assert_eq!(t.fund().vote_request(&d, &id, &false), RequestStatus::Rejected);
    assert_eq!(t.fund().try_vote_request(&t.organizer, &id, &true), Err(Ok(Error::RequestClosed)));
    assert_eq!(t.fund().get_accounting().reserved, 0);
}

#[test]
fn unexecuted_approval_lapses_and_releases_reservation() {
    // T6: reservation abuse
    let (t, [a, b, c, _d]) = req_setup();
    let id = t.fund().submit_request(&a, &400, &a, &memo(&t.env));
    t.fund().vote_request(&b, &id, &true);
    t.fund().vote_request(&c, &id, &true);
    assert_eq!(t.fund().try_expire_request(&id), Err(Ok(Error::NotYetExpirable)));
    t.env.ledger().set_timestamp(1_000_000 + 2 * DAY + 1);
    assert_eq!(t.fund().try_execute_request(&id), Err(Ok(Error::ExecutionWindowClosed)));
    assert_eq!(t.fund().expire_request(&id), RequestStatus::Lapsed);
    let acc = t.fund().get_accounting();
    assert_eq!((acc.fund_balance, acc.reserved), (1_000, 0));
    t.check_invariants();
}

#[test]
fn stalled_vote_expires_without_payment() {
    let (t, [a, b, _c, _d]) = req_setup();
    let id = t.fund().submit_request(&a, &100, &a, &memo(&t.env));
    t.fund().vote_request(&b, &id, &true);
    t.env.ledger().set_timestamp(1_000_000 + 3 * DAY + 1);
    assert_eq!(t.fund().try_vote_request(&t.organizer, &id, &true), Err(Ok(Error::RequestClosed)));
    assert_eq!(t.fund().expire_request(&id), RequestStatus::Expired);
    assert_eq!(t.fund().try_execute_request(&id), Err(Ok(Error::RequestClosed)));
}

#[test]
fn quorum_without_liquidity_waits_then_reserves() {
    let t = setup();
    let a = t.member(1_000);
    let b = t.member(1_000);
    let c = t.member(1_000);
    t.fund().deposit(&a, &100);
    let id = t.fund().submit_request(&a, &300, &a, &memo(&t.env));
    t.fund().vote_request(&b, &id, &true);
    assert_eq!(t.fund().vote_request(&c, &id, &true), RequestStatus::Submitted);
    assert_eq!(t.fund().try_reserve_request(&id), Err(Ok(Error::InsufficientFunds)));
    assert_eq!(t.fund().try_execute_request(&id), Err(Ok(Error::RequestClosed)));
    // Direct transfers do not count as liquidity (T7).
    t.token().transfer(&b, &t.fund_id, &500);
    assert_eq!(t.fund().try_reserve_request(&id), Err(Ok(Error::InsufficientFunds)));
    t.fund().deposit(&b, &200);
    t.fund().reserve_request(&id);
    assert_eq!(t.fund().get_request(&id).unwrap().status, RequestStatus::Approved);
    t.fund().execute_request(&id);
    t.check_invariants();
}

#[test]
fn delegates_voting_body_restricts_voters() {
    let env_t = {
        let t = setup();
        t
    };
    let t = env_t;
    // Reconfigure: a second fund that uses Delegates.
    let fund_id = t.env.register(CuotitaFund, ());
    let f = CuotitaFundClient::new(&t.env, &fund_id);
    let mut c = t.fund().get_config();
    c.voting_body = VotingBody::Delegates;
    c.quorum_m = 1;
    f.initialize(&t.organizer, &c);
    let a = Address::generate(&t.env);
    let d = Address::generate(&t.env);
    let x = Address::generate(&t.env);
    f.join(&a);
    f.join(&d);
    f.join(&x);
    // No delegates yet → no eligible voters.
    assert_eq!(f.try_submit_request(&a, &10, &a, &memo(&t.env)), Err(Ok(Error::NoEligibleVoters)));
    let pid = f.propose(&a, &ProposalKind::AddDelegate(d.clone()));
    f.vote(&a, &pid, &true);
    f.vote(&x, &pid, &true);
    f.vote(&t.organizer, &pid, &true);
    assert!(f.get_member(&d).unwrap().delegate);
    let id = f.submit_request(&a, &10, &a, &memo(&t.env));
    assert_eq!(f.try_vote_request(&x, &id, &true), Err(Ok(Error::NotEligible)));
    assert_eq!(f.vote_request(&d, &id, &true), RequestStatus::Submitted); // no funds yet: waits
}

#[test]
fn dissolution_blocked_while_reservation_open() {
    let (t, [a, b, c, d]) = req_setup();
    let id = t.fund().submit_request(&a, &100, &a, &memo(&t.env));
    t.fund().vote_request(&b, &id, &true);
    t.fund().vote_request(&c, &id, &true);
    // E = 5 → 4 approvals needed; the 4th vote applies Dissolve and must fail.
    let pid = t.fund().propose(&a, &ProposalKind::Dissolve);
    t.fund().vote(&a, &pid, &true);
    t.fund().vote(&b, &pid, &true);
    t.fund().vote(&c, &pid, &true);
    assert_eq!(t.fund().try_vote(&d, &pid, &true), Err(Ok(Error::PendingObligations)));
    t.fund().execute_request(&id);
    t.fund().vote(&d, &pid, &true);
    assert_eq!(t.fund().get_status(), FundStatus::Dissolved);
    t.check_invariants();
}

#[test]
fn wrong_module_rejects_request_entrypoints() {
    let t = setup();
    let fund_id = t.env.register(CuotitaFund, ());
    let f = CuotitaFundClient::new(&t.env, &fund_id);
    let mut c = t.fund().get_config();
    c.module = DisbursementModule::Goal;
    f.initialize(&t.organizer, &c);
    assert_eq!(
        f.try_submit_request(&t.organizer, &10, &t.organizer, &memo(&t.env)),
        Err(Ok(Error::WrongModule))
    );
}

#[test]
fn invalid_request_config_rejected() {
    let t = setup();
    let fund_id = t.env.register(CuotitaFund, ());
    let f = CuotitaFundClient::new(&t.env, &fund_id);
    let mut c = t.fund().get_config();
    c.request.exec_secs = 60;
    assert_eq!(f.try_initialize(&t.organizer, &c), Err(Ok(Error::InvalidRequestConfig)));
}
