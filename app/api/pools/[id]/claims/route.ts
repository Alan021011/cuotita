import { NextResponse } from 'next/server';
import { createClaim, listClaims } from '@/lib/claims';
import { getPoolWithTotal } from '@/lib/pools';
import { requireSignedAddress } from '@/lib/server-auth';
import { verifyClaimSubmissionOnChain, usdcToContractAmount } from '@/lib/escrow';

const ALLOWED_CATEGORIES = ['pantalla', 'freno', 'retrovisor', 'llanta', 'cadena', 'luces', 'otro'];
/** Rough cap so a photo data URL can't blow up the row (~4MB before base64 overhead). */
const MAX_PHOTO_LENGTH = 5_500_000;

export async function GET(
  request: Request,
  { params }: { params: Promise<{ id: string }> }
) {
  const { id } = await params;
  try {
    const claims = await listClaims(id);
    return NextResponse.json(claims);
  } catch (error) {
    console.error('Error listing claims:', error);
    return NextResponse.json({ error: 'Internal Server Error' }, { status: 500 });
  }
}

export async function POST(
  request: Request,
  { params }: { params: Promise<{ id: string }> }
) {
  const { id } = await params;
  try {
    const pool = await getPoolWithTotal(id);
    if (!pool) {
      return NextResponse.json({ error: 'Fondo no encontrado' }, { status: 404 });
    }

    const auth = await requireSignedAddress(request);
    if (!auth.ok) return auth.response;

    const body = await request.json();
    const { id: claimId, requesterName, category, amountBs, amountUsdc, photoDataUrl, quoteDataUrl, description, escrowTxHash } = body;

    if (!category || !ALLOWED_CATEGORIES.includes(category)) {
      return NextResponse.json({ error: 'Categoría de daño inválida' }, { status: 400 });
    }

    if (!amountUsdc || typeof amountUsdc !== 'string' || isNaN(Number(amountUsdc)) || Number(amountUsdc) <= 0) {
      return NextResponse.json({ error: 'El monto en USDC debe ser un número positivo' }, { status: 400 });
    }

    if (!photoDataUrl || typeof photoDataUrl !== 'string' || !photoDataUrl.startsWith('data:image/')) {
      return NextResponse.json({ error: 'Adjunta una foto del daño' }, { status: 400 });
    }

    if (photoDataUrl.length > MAX_PHOTO_LENGTH) {
      return NextResponse.json({ error: 'La foto es demasiado grande' }, { status: 400 });
    }

    if (pool.escrowContractId) {
      if (!claimId || typeof claimId !== 'string' || !escrowTxHash || typeof escrowTxHash !== 'string') {
        return NextResponse.json({ error: 'Falta el id o el hash de la transacción de escrow' }, { status: 400 });
      }
      const verification = await verifyClaimSubmissionOnChain(escrowTxHash, pool.escrowContractId, {
        claimant: auth.address,
        beneficiary: auth.address,
        amount: usdcToContractAmount(amountUsdc),
        claimId,
      });
      if (!verification.valid) {
        return NextResponse.json({ error: verification.error }, { status: 400 });
      }
    }

    const claim = await createClaim({
      id: pool.escrowContractId ? claimId : undefined,
      poolId: id,
      requesterAddress: auth.address,
      requesterName: requesterName?.trim(),
      category,
      amountBs: amountBs ? String(amountBs) : undefined,
      amountUsdc,
      photoDataUrl,
      quoteDataUrl: quoteDataUrl || undefined,
      description: description?.trim(),
    });

    return NextResponse.json(claim, { status: 201 });
  } catch (error) {
    console.error('Error creating claim:', error);
    return NextResponse.json({ error: 'Internal Server Error' }, { status: 500 });
  }
}
