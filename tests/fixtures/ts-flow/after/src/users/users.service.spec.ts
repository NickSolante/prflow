import { UsersService } from './users.service';

declare const describe: any, it: any, expect: any;

describe('UsersService', () => {
  it('creates', () => {
    const svc = new UsersService({ save: (d: any) => ({ id: 1, ...d }) } as any, { userCreated() {} } as any);
    expect(svc.create({ email: 'a@b.c', name: 'A', inviteCode: 'BETA' }).id).toBe(1);
  });
});
