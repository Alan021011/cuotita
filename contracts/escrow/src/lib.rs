#![no_std]

//! Cuotita escrow: holds a pool's USDC and only releases it to a claim's
//! beneficiary once enough delegates vote to approve it, or lets a stale
//! claim expire (no payout) if nobody resolves it in time. Replaces the
//! single organizer wallet as custodian — deposits still happen as plain
//! token transfers to this contract's own address, no new deposit entry
//! point needed.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, token, Address, Env, String, Vec,
};

#[contracttype]
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ClaimStatus {
    Pending,
    Approved,
    Rejected,
    Expired,
}

#[contracttype]
#[derive(Clone)]
pub struct Claim {
    pub claimant: Address,
    pub beneficiary: Address,
    pub amount: i128,
    pub created_at: u64,
    pub status: ClaimStatus,
    pub approvals: Vec<Address>,
    pub rejections: Vec<Address>,
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    NotOrganizer = 3,
    NotDelegate = 4,
    AlreadyDelegate = 5,
    InvalidQuorum = 6,
    InvalidAmount = 7,
    ClaimNotFound = 8,
    ClaimAlreadyResolved = 9,
    AlreadyVoted = 10,
    InsufficientBalance = 11,
    NotYetExpirable = 12,
    ClaimAlreadyExists = 13,
}

#[derive(Clone)]
#[contracttype]
enum DataKey {
    Organizer,
    Token,
    Quorum,
    TimeoutSecs,
    Delegates,
    Claim(String),
}

#[contract]
pub struct CuotitaEscrow;

#[contractimpl]
impl CuotitaEscrow {
    /// One-time setup per pool. `quorum` is how many delegate votes (for or
    /// against) resolve a claim; `timeout_secs` is how long a claim can sit
    /// unresolved before anyone can expire it (no payout either way).
    pub fn initialize(
        env: Env,
        organizer: Address,
        token: Address,
        quorum: u32,
        timeout_secs: u64,
    ) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Organizer) {
            return Err(Error::AlreadyInitialized);
        }
        if quorum == 0 {
            return Err(Error::InvalidQuorum);
        }
        organizer.require_auth();

        env.storage().instance().set(&DataKey::Organizer, &organizer);
        env.storage().instance().set(&DataKey::Token, &token);
        env.storage().instance().set(&DataKey::Quorum, &quorum);
        env.storage()
            .instance()
            .set(&DataKey::TimeoutSecs, &timeout_secs);
        env.storage()
            .instance()
            .set(&DataKey::Delegates, &Vec::<Address>::new(&env));
        Ok(())
    }

    pub fn add_delegate(env: Env, organizer: Address, delegate: Address) -> Result<(), Error> {
        Self::require_organizer(&env, &organizer)?;
        let mut delegates = Self::delegates(&env)?;
        if delegates.contains(&delegate) {
            return Err(Error::AlreadyDelegate);
        }
        delegates.push_back(delegate);
        env.storage().instance().set(&DataKey::Delegates, &delegates);
        Ok(())
    }

    pub fn remove_delegate(env: Env, organizer: Address, delegate: Address) -> Result<(), Error> {
        Self::require_organizer(&env, &organizer)?;
        let delegates = Self::delegates(&env)?;
        let mut next = Vec::new(&env);
        for d in delegates.iter() {
            if d != delegate {
                next.push_back(d);
            }
        }
        env.storage().instance().set(&DataKey::Delegates, &next);
        Ok(())
    }

    pub fn get_delegates(env: Env) -> Result<Vec<Address>, Error> {
        Self::delegates(&env)
    }

    /// Current balance held in escrow by this contract.
    pub fn balance(env: Env) -> Result<i128, Error> {
        let token_id: Address = Self::get(&env, &DataKey::Token)?;
        Ok(token::Client::new(&env, &token_id).balance(&env.current_contract_address()))
    }

    /// Anyone who already has a Pollar-signed session can submit a claim;
    /// the caller is the claimant, not necessarily the beneficiary (matches
    /// the existing claim form, which lets you file on behalf of yourself).
    ///
    /// `claim_id` is supplied by the caller instead of auto-generated — the
    /// app passes the same id it already uses for the claim's off-chain
    /// record (category, photo, description), so the on-chain and the
    /// database claim are always the same id and no one has to decode a
    /// Soroban return value just to find out what id got assigned.
    pub fn submit_claim(
        env: Env,
        claimant: Address,
        beneficiary: Address,
        amount: i128,
        claim_id: String,
    ) -> Result<(), Error> {
        claimant.require_auth();
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        if env.storage().instance().has(&DataKey::Claim(claim_id.clone())) {
            return Err(Error::ClaimAlreadyExists);
        }

        let claim = Claim {
            claimant,
            beneficiary,
            amount,
            created_at: env.ledger().timestamp(),
            status: ClaimStatus::Pending,
            approvals: Vec::new(&env),
            rejections: Vec::new(&env),
        };
        env.storage().instance().set(&DataKey::Claim(claim_id), &claim);
        Ok(())
    }

    pub fn get_claim(env: Env, claim_id: String) -> Result<Claim, Error> {
        Self::get(&env, &DataKey::Claim(claim_id))
    }

    /// A registered delegate votes once per claim. Reaching quorum on
    /// approval releases `amount` to the beneficiary immediately; reaching
    /// quorum on rejection just closes the claim with no payout.
    pub fn vote(env: Env, delegate: Address, claim_id: String, approve: bool) -> Result<ClaimStatus, Error> {
        delegate.require_auth();

        let delegates = Self::delegates(&env)?;
        if !delegates.contains(&delegate) {
            return Err(Error::NotDelegate);
        }

        let mut claim: Claim = Self::get(&env, &DataKey::Claim(claim_id.clone()))?;
        if claim.status != ClaimStatus::Pending {
            return Err(Error::ClaimAlreadyResolved);
        }
        if claim.approvals.contains(&delegate) || claim.rejections.contains(&delegate) {
            return Err(Error::AlreadyVoted);
        }

        if approve {
            claim.approvals.push_back(delegate);
        } else {
            claim.rejections.push_back(delegate);
        }

        let quorum: u32 = Self::get(&env, &DataKey::Quorum)?;
        if claim.approvals.len() >= quorum {
            let token_id: Address = Self::get(&env, &DataKey::Token)?;
            let token_client = token::Client::new(&env, &token_id);
            let available = token_client.balance(&env.current_contract_address());
            if available < claim.amount {
                return Err(Error::InsufficientBalance);
            }
            token_client.transfer(
                &env.current_contract_address(),
                &claim.beneficiary,
                &claim.amount,
            );
            claim.status = ClaimStatus::Approved;
        } else if claim.rejections.len() >= quorum {
            claim.status = ClaimStatus::Rejected;
        }

        env.storage().instance().set(&DataKey::Claim(claim_id), &claim);
        Ok(claim.status)
    }

    /// Anyone can call this once the timeout has passed on a claim nobody
    /// resolved — closes it with no payout so the pool isn't stuck forever.
    /// It does NOT pay the claimant: a stuck vote is treated as "try again",
    /// not as "pay by default", so this can't be used to skip quorum.
    pub fn expire_claim(env: Env, claim_id: String) -> Result<(), Error> {
        let mut claim: Claim = Self::get(&env, &DataKey::Claim(claim_id.clone()))?;
        if claim.status != ClaimStatus::Pending {
            return Err(Error::ClaimAlreadyResolved);
        }
        let timeout_secs: u64 = Self::get(&env, &DataKey::TimeoutSecs)?;
        if env.ledger().timestamp() < claim.created_at + timeout_secs {
            return Err(Error::NotYetExpirable);
        }
        claim.status = ClaimStatus::Expired;
        env.storage().instance().set(&DataKey::Claim(claim_id), &claim);
        Ok(())
    }

    fn require_organizer(env: &Env, caller: &Address) -> Result<(), Error> {
        let organizer: Address = Self::get(env, &DataKey::Organizer)?;
        if *caller != organizer {
            return Err(Error::NotOrganizer);
        }
        caller.require_auth();
        Ok(())
    }

    fn delegates(env: &Env) -> Result<Vec<Address>, Error> {
        Self::get(env, &DataKey::Delegates)
    }

    fn get<T: soroban_sdk::TryFromVal<Env, soroban_sdk::Val>>(
        env: &Env,
        key: &DataKey,
    ) -> Result<T, Error> {
        env.storage()
            .instance()
            .get(key)
            .ok_or(Error::NotInitialized)
    }
}

#[cfg(test)]
mod test;
