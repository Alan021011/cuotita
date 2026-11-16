import { xdr, scValToNative } from "@stellar/stellar-sdk";
import type { VerificationResult } from "./stellar";

const HORIZON_URL = process.env.NEXT_PUBLIC_STELLAR_NETWORK === 'mainnet'
  ? 'https://horizon.stellar.org'
  : 'https://horizon-testnet.stellar.org';

interface InvokeHostFunctionOp {
  type: string;
  transaction_successful: boolean;
  source_account: string;
  function: string;
  parameters: { type: string; value: string }[];
}

/**
 * Pulls the single `invoke_host_function` operation out of a transaction's
 * operation list via Horizon, decoding the contract id, method name, caller
 * and every argument — unlike verifyEarnTxOnRPC (which can't decode amounts
 * for a third-party contract), this is our own contract, so we know exactly
 * what each argument means and can check all of it.
 */
async function fetchInvokeContractCall(hash: string): Promise<
  | { ok: true; contractId: string; method: string; caller: string; args: unknown[] }
  | { ok: false; error: string }
> {
  const res = await fetch(`${HORIZON_URL}/transactions/${hash}/operations?limit=20`);
  if (res.status === 404) return { ok: false, error: "Transaction does not exist on Horizon or is too old" };
  if (!res.ok) return { ok: false, error: `Horizon error ${res.status}` };

  const json = await res.json();
  const records: InvokeHostFunctionOp[] = json._embedded?.records || [];
  const op = records.find((r) => r.type === "invoke_host_function");
  if (!op) return { ok: false, error: "No contract call found in this transaction" };
  if (!op.transaction_successful) return { ok: false, error: "Transaction failed on-chain" };
  if (op.function !== "HostFunctionTypeHostFunctionTypeInvokeContract") {
    return { ok: false, error: "Not a contract-invocation transaction" };
  }

  const [contractParam, methodParam, ...argParams] = op.parameters;
  if (!contractParam || !methodParam) {
    return { ok: false, error: "Malformed invoke_host_function parameters" };
  }

  try {
    const decode = (p: { value: string }) => scValToNative(xdr.ScVal.fromXDR(p.value, "base64"));
    const contractId = String(decode(contractParam));
    const method = String(decode(methodParam));
    const args = argParams.map(decode);
    return { ok: true, contractId, method, caller: op.source_account, args };
  } catch {
    return { ok: false, error: "Could not decode contract call parameters" };
  }
}

/** Verifies a `submit_claim(claimant, beneficiary, amount, claim_id)` call landed on-chain exactly as claimed. */
export async function verifyClaimSubmissionOnChain(
  hash: string,
  contractId: string,
  expected: { claimant: string; beneficiary: string; amount: string; claimId: string }
): Promise<VerificationResult> {
  const call = await fetchInvokeContractCall(hash);
  if (!call.ok) return { valid: false, error: call.error };
  if (call.contractId !== contractId) {
    return { valid: false, error: `Wrong contract: expected ${contractId}, got ${call.contractId}` };
  }
  if (call.method !== "submit_claim") {
    return { valid: false, error: `Wrong method: expected submit_claim, got ${call.method}` };
  }
  if (call.caller !== expected.claimant) {
    return { valid: false, error: `Signer mismatch: expected ${expected.claimant}, got ${call.caller}` };
  }
  const [claimant, beneficiary, amount, claimId] = call.args;
  if (claimant !== expected.claimant) return { valid: false, error: "Claimant argument mismatch" };
  if (beneficiary !== expected.beneficiary) return { valid: false, error: "Beneficiary argument mismatch" };
  if (String(amount) !== expected.amount) return { valid: false, error: "Amount argument mismatch" };
  if (claimId !== expected.claimId) return { valid: false, error: "Claim id argument mismatch" };
  return { valid: true, from: call.caller };
}

/** Verifies a `vote(delegate, claim_id, approve)` call landed on-chain exactly as claimed. */
export async function verifyVoteOnChain(
  hash: string,
  contractId: string,
  expected: { delegate: string; claimId: string; approve: boolean }
): Promise<VerificationResult> {
  const call = await fetchInvokeContractCall(hash);
  if (!call.ok) return { valid: false, error: call.error };
  if (call.contractId !== contractId) {
    return { valid: false, error: `Wrong contract: expected ${contractId}, got ${call.contractId}` };
  }
  if (call.method !== "vote") {
    return { valid: false, error: `Wrong method: expected vote, got ${call.method}` };
  }
  if (call.caller !== expected.delegate) {
    return { valid: false, error: `Signer mismatch: expected ${expected.delegate}, got ${call.caller}` };
  }
  const [delegate, claimId, approve] = call.args;
  if (delegate !== expected.delegate) return { valid: false, error: "Delegate argument mismatch" };
  if (claimId !== expected.claimId) return { valid: false, error: "Claim id argument mismatch" };
  if (Boolean(approve) !== expected.approve) return { valid: false, error: "Decision argument mismatch" };
  return { valid: true, from: call.caller };
}

/** Verifies an `add_delegate(organizer, delegate)` call landed on-chain exactly as claimed. */
export async function verifyAddDelegateOnChain(
  hash: string,
  contractId: string,
  expected: { organizer: string; delegate: string }
): Promise<VerificationResult> {
  const call = await fetchInvokeContractCall(hash);
  if (!call.ok) return { valid: false, error: call.error };
  if (call.contractId !== contractId) {
    return { valid: false, error: `Wrong contract: expected ${contractId}, got ${call.contractId}` };
  }
  if (call.method !== "add_delegate") {
    return { valid: false, error: `Wrong method: expected add_delegate, got ${call.method}` };
  }
  if (call.caller !== expected.organizer) {
    return { valid: false, error: `Signer mismatch: expected ${expected.organizer}, got ${call.caller}` };
  }
  const [organizer, delegate] = call.args;
  if (organizer !== expected.organizer) return { valid: false, error: "Organizer argument mismatch" };
  if (delegate !== expected.delegate) return { valid: false, error: "Delegate argument mismatch" };
  return { valid: true, from: call.caller };
}

/**
 * Verifies a deposit into an escrow-backed pool: a USDC token-contract
 * `transfer(from, to, amount)` call, not a classic payment op (a classic
 * payment can't target a contract address at all).
 */
export async function verifyDepositOnChain(
  hash: string,
  usdcContractId: string,
  expected: { from: string; to: string; amount: string }
): Promise<VerificationResult> {
  const call = await fetchInvokeContractCall(hash);
  if (!call.ok) return { valid: false, error: call.error };
  if (call.contractId !== usdcContractId) {
    return { valid: false, error: `Wrong token contract: expected ${usdcContractId}, got ${call.contractId}` };
  }
  if (call.method !== "transfer") {
    return { valid: false, error: `Wrong method: expected transfer, got ${call.method}` };
  }
  if (call.caller !== expected.from) {
    return { valid: false, error: `Signer mismatch: expected ${expected.from}, got ${call.caller}` };
  }
  const [from, to, amount] = call.args;
  if (from !== expected.from) return { valid: false, error: "Sender argument mismatch" };
  if (to !== expected.to) return { valid: false, error: "Recipient argument mismatch" };
  if (String(amount) !== expected.amount) return { valid: false, error: "Amount argument mismatch" };
  return { valid: true, from: call.caller };
}

/** Stroops-style conversion: Cuotita stores USDC amounts as decimal strings, the contract wants integer base units (7 decimals, same as Stellar assets). */
export function usdcToContractAmount(amountUsdc: string): string {
  const [int, frac = ""] = amountUsdc.split(".");
  const fracPadded = frac.padEnd(7, "0").slice(0, 7);
  const combined = `${int}${fracPadded}`.replace(/^0+(?=\d)/, "");
  return combined || "0";
}
