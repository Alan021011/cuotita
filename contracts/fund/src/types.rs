use soroban_sdk::{contracterror, contracttype, Address, BytesN, Vec};

pub const MIN_MEMBERS: u32 = 2;
pub const MAX_MEMBERS: u32 = 50;
pub const PROPOSAL_TTL_SECS: u64 = 7 * 24 * 60 * 60;

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Admission {
    Open,
    Approval,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FixedContribution {
    pub amount: i128,
    pub period_secs: u64,
    pub grace_secs: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Contribution {
    Open,
    Fixed(FixedContribution),
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VotingBody {
    Delegates,
    AllMembers,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DisbursementModule {
    QuorumRequests,
    Rotation,
    Goal,
}

/// Quorum-requests module parameters (ignored by other modules).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequestConfig {
    pub cap: i128,
    pub vote_secs: u64,
    pub exec_secs: u64,
}

/// Fixed at initialization. There is no entrypoint that changes it.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FundConfig {
    pub asset: Address,
    pub admission: Admission,
    pub max_members: u32,
    pub contribution: Contribution,
    pub voting_body: VotingBody,
    pub module: DisbursementModule,
    /// Disbursement threshold `m` (used by the quorum-requests module).
    pub quorum_m: u32,
    pub request: RequestConfig,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FundStatus {
    Active,
    Dissolved,
}

/// Mutually exclusive accounting categories (SPEC §5.1).
#[contracttype]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Totals {
    pub fund_balance: i128,
    pub reserved: i128,
    pub claimable: i128,
    pub liabilities: i128,
}

/// Read model returned by `get_accounting` (SPEC §5.2).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Accounting {
    pub sac_balance: i128,
    pub fund_balance: i128,
    pub reserved: i128,
    pub claimable: i128,
    pub liabilities: i128,
    pub unallocated: i128,
    pub spendable: i128,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemberStatus {
    Pending,
    Active,
    Left,
    Removed,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Member {
    pub status: MemberStatus,
    pub delegate: bool,
    /// Historical, informational; not a liability.
    pub contributed: i128,
    /// Amounts already returned to the member (refunds, dissolution shares withdrawn count via claimable).
    pub refunded: i128,
    pub claimable: i128,
    /// Owed but not received; never counted as an asset.
    pub dues: i128,
    pub joined_seq: u32,
    pub joined_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProposalKind {
    AddDelegate(Address),
    RemoveDelegate(Address),
    RemoveMember(Address),
    AllocateSurplus(i128),
    Dissolve,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProposalStatus {
    Open,
    Approved,
    Rejected,
    Expired,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Proposal {
    pub id: u32,
    pub proposer: Address,
    pub kind: ProposalKind,
    /// Eligible voters snapshotted at creation, after exclusions.
    pub eligible: Vec<Address>,
    pub threshold: u32,
    pub approvals: u32,
    pub rejections: u32,
    pub created_at: u64,
    pub status: ProposalStatus,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RequestStatus {
    /// Voting open (or quorum reached but waiting for funds).
    Submitted,
    /// Amount reserved; executable until `approved_at + exec_secs`.
    Approved,
    Executed,
    Rejected,
    /// Voting window ended without a reservation.
    Expired,
    /// Approved but not executed in time; reservation released.
    Lapsed,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Request {
    pub id: u32,
    pub requester: Address,
    pub recipient: Address,
    pub amount: i128,
    pub memo_hash: BytesN<32>,
    pub eligible: Vec<Address>,
    pub approvals: u32,
    pub rejections: u32,
    pub created_at: u64,
    pub quorum_reached: bool,
    pub approved_at: u64,
    pub status: RequestStatus,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Config,
    Organizer,
    Status,
    Totals,
    StartedAt,
    MemberSeq,
    /// Current Pending + Active members (bounded by `max_members`).
    MemberList,
    Member(Address),
    /// Fixed contributions: paid flag per (member, period).
    Paid(Address, u64),
    /// Fixed contributions: missed contribution already recorded.
    Missed(Address, u64),
    ProposalSeq,
    Proposal(u32),
    Vote(u32, Address),
    RequestSeq,
    Request(u32),
    RequestVote(u32, Address),
}

/// Stable error codes grouped as in SPEC §12.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    // 1xx config
    AlreadyInitialized = 100,
    NotInitialized = 101,
    InvalidMaxMembers = 102,
    InvalidContribution = 103,
    InvalidQuorum = 104,
    IncompatibleModules = 105,
    InvalidRequestConfig = 106,
    // 2xx auth / membership
    NotMember = 200,
    AlreadyMember = 201,
    MembersFull = 202,
    NotApprover = 203,
    NotPending = 204,
    OrganizerCannotBeDelegate = 205,
    AlreadyDelegate = 206,
    NotDelegate = 207,
    // 3xx accounting
    InvalidAmount = 300,
    WrongAmountForFixed = 301,
    AlreadyPaidPeriod = 302,
    NothingToWithdraw = 303,
    Insolvent = 304,
    NoDues = 305,
    PeriodNotOver = 306,
    NotFixedContribution = 307,
    NotLiableForPeriod = 308,
    AlreadyRecorded = 309,
    NoSurplus = 310,
    // 4xx governance
    ProposalNotFound = 400,
    ProposalClosed = 401,
    NotEligible = 402,
    AlreadyVoted = 403,
    NoEligibleVoters = 404,
    ProposalNotExpired = 405,
    InvalidTarget = 406,
    // 5xx module / lifecycle state
    FundDissolved = 500,
    PendingObligations = 501,
    WrongModule = 502,
    RequestNotFound = 503,
    RequestClosed = 504,
    AmountOverCap = 505,
    NotYetExpirable = 506,
    ExecutionWindowClosed = 507,
    InsufficientFunds = 508,
}
