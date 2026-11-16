import { drizzle as drizzleNeon, NeonHttpDatabase } from 'drizzle-orm/neon-http';
import { neon } from '@neondatabase/serverless';
import { drizzle as drizzleLibSQL } from 'drizzle-orm/libsql';
import { createClient } from '@libsql/client';
import * as schema from './schema';
import fs from 'fs';
import path from 'path';

let dbInstance: NeonHttpDatabase<typeof schema> | ReturnType<typeof drizzleLibSQL>;
let initLocalDb = async () => {};
let initialized = false;

if (process.env.DATABASE_URL) {
  const sql = neon(process.env.DATABASE_URL);
  dbInstance = drizzleNeon({ client: sql, schema });
} else {
  const dataDir = path.join(process.cwd(), 'data');
  if (!fs.existsSync(dataDir)) {
    fs.mkdirSync(dataDir, { recursive: true });
  }
  const client = createClient({ url: 'file:data/local.db' });

  dbInstance = drizzleLibSQL({ client, schema });

  initLocalDb = async () => {
    if (initialized) return;
    initialized = true;
    try {
      await client.executeMultiple(`
        CREATE TABLE IF NOT EXISTS pools (
          id TEXT PRIMARY KEY,
          name TEXT NOT NULL,
          description TEXT,
          goal_amount TEXT NOT NULL,
          deadline INTEGER,
          organizer_address TEXT NOT NULL,
          organizer_user_id TEXT NOT NULL,
          status TEXT DEFAULT 'open' NOT NULL,
          escrow_contract_id TEXT,
          created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS contributions (
          id TEXT PRIMARY KEY,
          pool_id TEXT NOT NULL REFERENCES pools(id),
          contributor_name TEXT,
          contributor_address TEXT,
          amount TEXT NOT NULL,
          tx_hash TEXT UNIQUE NOT NULL,
          status TEXT DEFAULT 'pending' NOT NULL,
          over_goal INTEGER DEFAULT 0 NOT NULL,
          created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS delegates (
          id TEXT PRIMARY KEY,
          pool_id TEXT NOT NULL REFERENCES pools(id),
          address TEXT NOT NULL,
          name TEXT,
          created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS claims (
          id TEXT PRIMARY KEY,
          pool_id TEXT NOT NULL REFERENCES pools(id),
          requester_address TEXT NOT NULL,
          requester_name TEXT,
          category TEXT NOT NULL,
          amount_bs TEXT,
          amount_usdc TEXT NOT NULL,
          photo_data_url TEXT NOT NULL,
          quote_data_url TEXT,
          description TEXT,
          status TEXT DEFAULT 'pending' NOT NULL,
          payout_tx_hash TEXT,
          created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS claim_approvals (
          id TEXT PRIMARY KEY,
          claim_id TEXT NOT NULL REFERENCES claims(id),
          delegate_address TEXT NOT NULL,
          decision TEXT NOT NULL,
          created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS earn_movements (
          id TEXT PRIMARY KEY,
          address TEXT NOT NULL,
          provider TEXT NOT NULL,
          opportunity_id TEXT NOT NULL,
          kind TEXT NOT NULL,
          amount TEXT NOT NULL,
          asset_code TEXT NOT NULL,
          tx_hash TEXT UNIQUE NOT NULL,
          created_at INTEGER NOT NULL
        );
      `);
      // CREATE TABLE IF NOT EXISTS above won't add this column to a pools
      // table that already existed before it — ALTER it in, ignoring the
      // "duplicate column" error on every run after the first.
      try {
        await client.execute(`ALTER TABLE pools ADD COLUMN escrow_contract_id TEXT`);
      } catch { }
    } catch (err) {
      console.error('Local DB init error:', err);
    }
  };
}

export { initLocalDb };
export const db = dbInstance as NeonHttpDatabase<typeof schema>;
