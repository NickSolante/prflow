export function listUsers(req: any, res: any) {
  const limit = Number(req.query.limit ?? 50);
  res.json({ users: [], limit });
}

export function itemById(req: any, res: any) {
  res.json({ id: req.params.id });
}

export function itemByName(req: any, res: any) {
  res.json({ name: req.params.name });
}
