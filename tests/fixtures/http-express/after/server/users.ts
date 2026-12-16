export function listUsers(req: any, res: any) {
  const limit = Number(req.query.limit ?? 50);
  res.json({ users: [], limit });
}
