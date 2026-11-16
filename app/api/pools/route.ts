import { NextResponse } from 'next/server';
import { createPool } from '../../../lib/pools';
import { requireSignedAddress } from '../../../lib/server-auth';

export async function POST(request: Request) {
  try {
    const auth = await requireSignedAddress(request);
    if (!auth.ok) return auth.response;

    const body = await request.json();
    const { name, description, goalAmount, deadline, organizerAddress, organizerUserId, escrowContractId } = body;

    if (auth.address !== organizerAddress || auth.address !== organizerUserId) {
      return NextResponse.json({ error: 'La sesión no coincide con el organizador.' }, { status: 403 });
    }

    if (!name || typeof name !== 'string' || name.trim() === '') {
      return NextResponse.json({ error: 'Name is required' }, { status: 400 });
    }

    if (
      !goalAmount ||
      typeof goalAmount !== 'string' ||
      isNaN(Number(goalAmount)) ||
      Number(goalAmount) <= 0
    ) {
      return NextResponse.json(
        { error: 'Goal amount must be a positive decimal string' },
        { status: 400 }
      );
    }

    if (
      !organizerAddress ||
      typeof organizerAddress !== 'string' ||
      !organizerAddress.startsWith('G') ||
      organizerAddress.length !== 56
    ) {
      return NextResponse.json({ error: 'Invalid organizer address' }, { status: 400 });
    }

    if (!organizerUserId || typeof organizerUserId !== 'string' || organizerUserId.trim() === '') {
      return NextResponse.json({ error: 'Organizer User ID is required' }, { status: 400 });
    }

    let parsedDeadline: Date | null = null;
    if (deadline) {
      parsedDeadline = new Date(deadline);
      if (parsedDeadline.getTime() < Date.now()) {
        return NextResponse.json({ error: 'Deadline cannot be in the past' }, { status: 400 });
      }
    }

    // Feature flag, not a deploy button: Pollar's SDK can invoke a contract
    // but can't deploy one, so this only accepts the address of a Soroban
    // escrow contract the organizer already deployed and initialized
    // themselves (e.g. via the Stellar CLI). Existing pools are untouched —
    // they stay on the legacy organizer-wallet custody model.
    if (escrowContractId !== undefined && escrowContractId !== null && escrowContractId !== '') {
      if (typeof escrowContractId !== 'string' || !/^C[A-Z2-7]{55}$/.test(escrowContractId)) {
        return NextResponse.json({ error: 'Invalid escrow contract address' }, { status: 400 });
      }
    }

    const pool = await createPool({
      name: name.trim(),
      description: description?.trim(),
      goalAmount,
      deadline: parsedDeadline,
      organizerAddress,
      organizerUserId,
      escrowContractId: escrowContractId || undefined,
    });

    // eslint-disable-next-line @typescript-eslint/no-unused-vars
    const { organizerUserId: _unused, ...publicPool } = pool;

    return NextResponse.json(publicPool, { status: 201 });
  } catch (error) {
    console.error('Error creating pool:', error);
    return NextResponse.json({ error: 'Internal Server Error' }, { status: 500 });
  }
}
