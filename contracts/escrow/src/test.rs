use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    token::StellarAssetClient,
    Env, String,
};

struct Setup {
    env: Env,
    contract_id: Address,
    token_id: Address,
    organizer: Address,
    delegate_a: Address,
    delegate_b: Address,
    beneficiary: Address,
    claimant: Address,
}

/// Quorum of 2, 7-day timeout, a pool pre-funded with 1_000 units, two
/// registered delegates — the shape every test starts from.
fn setup() -> Setup {
    let env = Env::default();
    env.mock_all_auths();

    let organizer = Address::generate(&env);
    let delegate_a = Address::generate(&env);
    let delegate_b = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let claimant = Address::generate(&env);
    let depositor = Address::generate(&env);

    let token_admin = Address::generate(&env);
    let token_contract = env.register_stellar_asset_contract_v2(token_admin.clone());
    let token_id = token_contract.address();
    StellarAssetClient::new(&env, &token_id).mint(&depositor, &1_000);

    let contract_id = env.register(CuotitaEscrow, ());
    let client = CuotitaEscrowClient::new(&env, &contract_id);
    client.initialize(&organizer, &token_id, &2u32, &(7 * 24 * 60 * 60));
    client.add_delegate(&organizer, &delegate_a);
    client.add_delegate(&organizer, &delegate_b);

    // Deposits are plain token transfers to the contract's own address —
    // same primitive the app already uses, just a different destination.
    token::Client::new(&env, &token_id).transfer(&depositor, &contract_id, &1_000);

    Setup {
        env,
        contract_id,
        token_id,
        organizer,
        delegate_a,
        delegate_b,
        beneficiary,
        claimant,
    }
}

#[test]
fn full_approval_releases_funds_once() {
    let s = setup();
    let client = CuotitaEscrowClient::new(&s.env, &s.contract_id);

    let claim_id = String::from_str(&s.env, "claim-1");
    client.submit_claim(&s.claimant, &s.beneficiary, &300, &claim_id);
    assert_eq!(client.vote(&s.delegate_a, &claim_id, &true), ClaimStatus::Pending);
    assert_eq!(client.vote(&s.delegate_b, &claim_id, &true), ClaimStatus::Approved);

    let token_client = token::Client::new(&s.env, &s.token_id);
    assert_eq!(token_client.balance(&s.beneficiary), 300);
    assert_eq!(client.balance(), 700);
}

#[test]
fn quorum_not_reached_keeps_claim_pending_and_funds_locked() {
    let s = setup();
    let client = CuotitaEscrowClient::new(&s.env, &s.contract_id);

    let claim_id = String::from_str(&s.env, "claim-1");
    client.submit_claim(&s.claimant, &s.beneficiary, &300, &claim_id);
    client.vote(&s.delegate_a, &claim_id, &true);

    let claim = client.get_claim(&claim_id);
    assert_eq!(claim.status, ClaimStatus::Pending);
    assert_eq!(client.balance(), 1_000, "nothing should move before quorum");
}

#[test]
fn duplicate_vote_from_same_delegate_is_rejected() {
    let s = setup();
    let client = CuotitaEscrowClient::new(&s.env, &s.contract_id);

    let claim_id = String::from_str(&s.env, "claim-1");
    client.submit_claim(&s.claimant, &s.beneficiary, &300, &claim_id);
    client.vote(&s.delegate_a, &claim_id, &true);

    let result = client.try_vote(&s.delegate_a, &claim_id, &true);
    assert_eq!(result, Err(Ok(Error::AlreadyVoted)));
}

#[test]
fn resolved_claim_cannot_be_paid_twice() {
    let s = setup();
    let client = CuotitaEscrowClient::new(&s.env, &s.contract_id);

    let claim_id = String::from_str(&s.env, "claim-1");
    client.submit_claim(&s.claimant, &s.beneficiary, &300, &claim_id);
    client.vote(&s.delegate_a, &claim_id, &true);
    client.vote(&s.delegate_b, &claim_id, &true);
    assert_eq!(client.balance(), 700);

    let delegate_c = Address::generate(&s.env);
    client.add_delegate(&s.organizer, &delegate_c);
    let result = client.try_vote(&delegate_c, &claim_id, &true);

    assert_eq!(result, Err(Ok(Error::ClaimAlreadyResolved)));
    assert_eq!(client.balance(), 700, "a resolved claim must not pay out again");
}

#[test]
fn vote_from_a_non_delegate_is_unauthorized() {
    let s = setup();
    let client = CuotitaEscrowClient::new(&s.env, &s.contract_id);
    let outsider = Address::generate(&s.env);

    let claim_id = String::from_str(&s.env, "claim-1");
    client.submit_claim(&s.claimant, &s.beneficiary, &300, &claim_id);
    let result = client.try_vote(&outsider, &claim_id, &true);

    assert_eq!(result, Err(Ok(Error::NotDelegate)));
}

#[test]
fn quorum_reached_without_enough_balance_leaves_claim_pending() {
    let s = setup();
    let client = CuotitaEscrowClient::new(&s.env, &s.contract_id);

    // Ask for more than the pool actually holds (1_000).
    let claim_id = String::from_str(&s.env, "claim-1");
    client.submit_claim(&s.claimant, &s.beneficiary, &5_000, &claim_id);
    client.vote(&s.delegate_a, &claim_id, &true);
    let result = client.try_vote(&s.delegate_b, &claim_id, &true);

    assert_eq!(result, Err(Ok(Error::InsufficientBalance)));
    let claim = client.get_claim(&claim_id);
    assert_eq!(
        claim.status,
        ClaimStatus::Pending,
        "a failed payout must not silently mark the claim resolved"
    );
    assert_eq!(client.balance(), 1_000);
}

#[test]
fn rejection_quorum_closes_claim_with_no_payout() {
    let s = setup();
    let client = CuotitaEscrowClient::new(&s.env, &s.contract_id);

    let claim_id = String::from_str(&s.env, "claim-1");
    client.submit_claim(&s.claimant, &s.beneficiary, &300, &claim_id);
    client.vote(&s.delegate_a, &claim_id, &false);
    let status = client.vote(&s.delegate_b, &claim_id, &false);

    assert_eq!(status, ClaimStatus::Rejected);
    assert_eq!(client.balance(), 1_000);
}

#[test]
fn stalled_claim_expires_without_paying_anyone() {
    let s = setup();
    let client = CuotitaEscrowClient::new(&s.env, &s.contract_id);

    let claim_id = String::from_str(&s.env, "claim-1");
    client.submit_claim(&s.claimant, &s.beneficiary, &300, &claim_id);
    client.vote(&s.delegate_a, &claim_id, &true); // one vote, never reaches quorum

    let too_early = client.try_expire_claim(&claim_id);
    assert_eq!(too_early, Err(Ok(Error::NotYetExpirable)));

    s.env.ledger().with_mut(|l| {
        l.timestamp += 7 * 24 * 60 * 60 + 1;
    });
    client.expire_claim(&claim_id);

    let claim = client.get_claim(&claim_id);
    assert_eq!(claim.status, ClaimStatus::Expired);
    assert_eq!(client.balance(), 1_000, "expiry must never pay out by default");
}

#[test]
fn only_organizer_can_add_delegates() {
    let s = setup();
    let client = CuotitaEscrowClient::new(&s.env, &s.contract_id);
    let outsider = Address::generate(&s.env);
    let someone_new = Address::generate(&s.env);

    let result = client.try_add_delegate(&outsider, &someone_new);
    assert_eq!(result, Err(Ok(Error::NotOrganizer)));
}
