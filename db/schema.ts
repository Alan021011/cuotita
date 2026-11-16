import { pgTable, text, numeric, timestamp, pgEnum, boolean } from 'drizzle-orm/pg-core';
import { sqliteTable, text as sqliteText, integer as sqliteInteger } from 'drizzle-orm/sqlite-core';

const isLocal = !process.env.DATABASE_URL;

export const poolStatusEnum = pgEnum('pool_status', ['open', 'closed']);
export const contributionStatusEnum = pgEnum('contribution_status', ['pending', 'confirmed']);

const pgPools = pgTable('pools', {
  id: text('id').primaryKey(),
  name: text('name').notNull(),
  description: text('description'),
  goalAmount: numeric('goal_amount', { precision: 18, scale: 7 }).notNull(),
  deadline: timestamp('deadline', { withTimezone: true }),
  organizerAddress: text('organizer_address').notNull(),
  organizerUserId: text('organizer_user_id').notNull(),
  status: poolStatusEnum('status').default('open').notNull(),
  // Null = legacy pool, custody is still the organizer's own wallet. Set =
  // this pool's funds live in that Soroban escrow contract instead; claims
  // and votes for it go through the contract, not a manual organizer payout.
  escrowContractId: text('escrow_contract_id'),
  createdAt: timestamp('created_at', { withTimezone: true }).defaultNow().notNull(),
});

const sqlitePools = sqliteTable('pools', {
  id: sqliteText('id').primaryKey(),
  name: sqliteText('name').notNull(),
  description: sqliteText('description'),
  goalAmount: sqliteText('goal_amount').notNull(),
  deadline: sqliteInteger('deadline', { mode: 'timestamp' }),
  organizerAddress: sqliteText('organizer_address').notNull(),
  organizerUserId: sqliteText('organizer_user_id').notNull(),
  status: sqliteText('status').default('open').notNull(),
  escrowContractId: sqliteText('escrow_contract_id'),
  createdAt: sqliteInteger('created_at', { mode: 'timestamp' }).$defaultFn(() => new Date()).notNull(),
});

export const pools = (isLocal ? sqlitePools : pgPools) as typeof pgPools;

const pgContributions = pgTable('contributions', {
  id: text('id').primaryKey(),
  poolId: text('pool_id')
    .references(() => pgPools.id)
    .notNull(),
  contributorName: text('contributor_name'),
  contributorAddress: text('contributor_address'),
  amount: numeric('amount', { precision: 18, scale: 7 }).notNull(),
  txHash: text('tx_hash').unique().notNull(),
  status: contributionStatusEnum('status').default('pending').notNull(),
  overGoal: boolean('over_goal').default(false).notNull(),
  createdAt: timestamp('created_at', { withTimezone: true }).defaultNow().notNull(),
});

const sqliteContributions = sqliteTable('contributions', {
  id: sqliteText('id').primaryKey(),
  poolId: sqliteText('pool_id')
    .references(() => sqlitePools.id)
    .notNull(),
  contributorName: sqliteText('contributor_name'),
  contributorAddress: sqliteText('contributor_address'),
  amount: sqliteText('amount').notNull(),
  txHash: sqliteText('tx_hash').unique().notNull(),
  status: sqliteText('status').default('pending').notNull(),
  overGoal: sqliteInteger('over_goal', { mode: 'boolean' }).default(false).notNull(),
  createdAt: sqliteInteger('created_at', { mode: 'timestamp' }).$defaultFn(() => new Date()).notNull(),
});

export const contributions = (isLocal ? sqliteContributions : pgContributions) as typeof pgContributions;

export const claimStatusEnum = pgEnum('claim_status', ['pending', 'approved', 'rejected', 'paid']);
export const approvalDecisionEnum = pgEnum('approval_decision', ['approve', 'reject']);

const pgDelegates = pgTable('delegates', {
  id: text('id').primaryKey(),
  poolId: text('pool_id')
    .references(() => pgPools.id)
    .notNull(),
  address: text('address').notNull(),
  name: text('name'),
  createdAt: timestamp('created_at', { withTimezone: true }).defaultNow().notNull(),
});

const sqliteDelegates = sqliteTable('delegates', {
  id: sqliteText('id').primaryKey(),
  poolId: sqliteText('pool_id')
    .references(() => sqlitePools.id)
    .notNull(),
  address: sqliteText('address').notNull(),
  name: sqliteText('name'),
  createdAt: sqliteInteger('created_at', { mode: 'timestamp' }).$defaultFn(() => new Date()).notNull(),
});

export const delegates = (isLocal ? sqliteDelegates : pgDelegates) as typeof pgDelegates;

const pgClaims = pgTable('claims', {
  id: text('id').primaryKey(),
  poolId: text('pool_id')
    .references(() => pgPools.id)
    .notNull(),
  requesterAddress: text('requester_address').notNull(),
  requesterName: text('requester_name'),
  category: text('category').notNull(),
  amountBs: numeric('amount_bs', { precision: 18, scale: 2 }),
  amountUsdc: numeric('amount_usdc', { precision: 18, scale: 7 }).notNull(),
  photoDataUrl: text('photo_data_url').notNull(),
  quoteDataUrl: text('quote_data_url'),
  description: text('description'),
  status: claimStatusEnum('status').default('pending').notNull(),
  payoutTxHash: text('payout_tx_hash'),
  createdAt: timestamp('created_at', { withTimezone: true }).defaultNow().notNull(),
});

const sqliteClaims = sqliteTable('claims', {
  id: sqliteText('id').primaryKey(),
  poolId: sqliteText('pool_id')
    .references(() => sqlitePools.id)
    .notNull(),
  requesterAddress: sqliteText('requester_address').notNull(),
  requesterName: sqliteText('requester_name'),
  category: sqliteText('category').notNull(),
  amountBs: sqliteText('amount_bs'),
  amountUsdc: sqliteText('amount_usdc').notNull(),
  photoDataUrl: sqliteText('photo_data_url').notNull(),
  quoteDataUrl: sqliteText('quote_data_url'),
  description: sqliteText('description'),
  status: sqliteText('status').default('pending').notNull(),
  payoutTxHash: sqliteText('payout_tx_hash'),
  createdAt: sqliteInteger('created_at', { mode: 'timestamp' }).$defaultFn(() => new Date()).notNull(),
});

export const claims = (isLocal ? sqliteClaims : pgClaims) as typeof pgClaims;

const pgClaimApprovals = pgTable('claim_approvals', {
  id: text('id').primaryKey(),
  claimId: text('claim_id')
    .references(() => pgClaims.id)
    .notNull(),
  delegateAddress: text('delegate_address').notNull(),
  decision: approvalDecisionEnum('decision').notNull(),
  createdAt: timestamp('created_at', { withTimezone: true }).defaultNow().notNull(),
});

const sqliteClaimApprovals = sqliteTable('claim_approvals', {
  id: sqliteText('id').primaryKey(),
  claimId: sqliteText('claim_id')
    .references(() => sqliteClaims.id)
    .notNull(),
  delegateAddress: sqliteText('delegate_address').notNull(),
  decision: sqliteText('decision').notNull(),
  createdAt: sqliteInteger('created_at', { mode: 'timestamp' }).$defaultFn(() => new Date()).notNull(),
});

export const claimApprovals = (isLocal ? sqliteClaimApprovals : pgClaimApprovals) as typeof pgClaimApprovals;

export const earnKindEnum = pgEnum('earn_kind', ['deposit', 'withdraw']);

const pgEarnMovements = pgTable('earn_movements', {
  id: text('id').primaryKey(),
  address: text('address').notNull(),
  provider: text('provider').notNull(),
  opportunityId: text('opportunity_id').notNull(),
  kind: earnKindEnum('kind').notNull(),
  amount: numeric('amount', { precision: 18, scale: 7 }).notNull(),
  assetCode: text('asset_code').notNull(),
  txHash: text('tx_hash').unique().notNull(),
  createdAt: timestamp('created_at', { withTimezone: true }).defaultNow().notNull(),
});

const sqliteEarnMovements = sqliteTable('earn_movements', {
  id: sqliteText('id').primaryKey(),
  address: sqliteText('address').notNull(),
  provider: sqliteText('provider').notNull(),
  opportunityId: sqliteText('opportunity_id').notNull(),
  kind: sqliteText('kind').notNull(),
  amount: sqliteText('amount').notNull(),
  assetCode: sqliteText('asset_code').notNull(),
  txHash: sqliteText('tx_hash').unique().notNull(),
  createdAt: sqliteInteger('created_at', { mode: 'timestamp' }).$defaultFn(() => new Date()).notNull(),
});

export const earnMovements = (isLocal ? sqliteEarnMovements : pgEarnMovements) as typeof pgEarnMovements;
