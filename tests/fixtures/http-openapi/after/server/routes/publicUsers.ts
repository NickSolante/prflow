import { Router } from 'express';

export const publicUsers = Router();

export function getPublicUser(req: any, res: any) {
  res.json({ id: req.params.id, public: true });
}

publicUsers.get('/users/:id', getPublicUser);
