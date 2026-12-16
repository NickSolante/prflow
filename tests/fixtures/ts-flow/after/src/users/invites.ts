import { CreateUserDto } from './dto/create-user.dto';

const VALID = new Set(['WELCOME', 'BETA']);

export function isValidInvite(code: string): boolean {
  return VALID.has(normalise(code));
}

function normalise(code: string): string {
  return code.trim().toUpperCase();
}

export function assertInvite(dto: CreateUserDto): void {
  if (dto.inviteCode && !isValidInvite(dto.inviteCode)) {
    throw new Error('invalid invite');
  }
}
