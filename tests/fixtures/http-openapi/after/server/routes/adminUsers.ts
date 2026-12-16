import { Router } from 'express';

export const adminUsers = Router();

export function getAdminUser(req: any, res: any) {
  res.json({ id: req.params.id, admin: true, role: req.query.role });
}

adminUsers.get('/users/:id', getAdminUser);
