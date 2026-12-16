export class AddInvitedBy1700000000000 {
  async up(q: { query(sql: string): Promise<void> }): Promise<void> {
    await q.query(`ALTER TABLE "users" ADD "invited_by" integer`);
  }

  async down(q: { query(sql: string): Promise<void> }): Promise<void> {
    await q.query(`ALTER TABLE "users" DROP COLUMN "invited_by"`);
  }
}
