import { NextResponse } from 'next/server';
import { castApproval, getClaim, ClaimError } from '@/lib/claims';
import { getPool } from '@/lib/pools';
import { requireSignedAddress } from '@/lib/server-auth';
import { verifyVoteOnChain } from '@/lib/escrow';

export async function POST(
  request: Request,
  { params }: { params: Promise<{ id: string }> }
) {
  const { id } = await params;
  try {
    const auth = await requireSignedAddress(request);
    if (!auth.ok) return auth.response;

    const body = await request.json();
    const { decision, escrowTxHash } = body;

    if (decision !== 'approve' && decision !== 'reject') {
      return NextResponse.json({ error: 'Decisión inválida' }, { status: 400 });
    }

    const existingClaim = await getClaim(id);
    if (!existingClaim) {
      return NextResponse.json({ error: 'Reclamo no encontrado' }, { status: 404 });
    }
    const pool = await getPool(existingClaim.poolId);
    if (!pool) {
      return NextResponse.json({ error: 'Fondo no encontrado' }, { status: 404 });
    }

    if (pool.escrowContractId) {
      if (!escrowTxHash || typeof escrowTxHash !== 'string') {
        return NextResponse.json({ error: 'Falta el hash de la transacción de voto' }, { status: 400 });
      }
      const verification = await verifyVoteOnChain(escrowTxHash, pool.escrowContractId, {
        delegate: auth.address,
        claimId: id,
        approve: decision === 'approve',
      });
      if (!verification.valid) {
        return NextResponse.json({ error: verification.error }, { status: 400 });
      }
    }

    const claim = await castApproval({
      claimId: id,
      delegateAddress: auth.address,
      decision,
      escrowTxHash: pool.escrowContractId ? escrowTxHash : undefined,
    });

    return NextResponse.json(claim);
  } catch (error) {
    if (error instanceof ClaimError) {
      return NextResponse.json({ error: error.message }, { status: 400 });
    }
    console.error('Error casting vote:', error);
    return NextResponse.json({ error: 'Internal Server Error' }, { status: 500 });
  }
}
