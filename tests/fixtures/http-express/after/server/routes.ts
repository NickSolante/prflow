import { listUsers, itemById, itemByName } from './users';

export function register(app: any) {
  app.get('/api/users', listUsers);
  app.get('/api/items/:id', itemById);
  app.get('/api/items/:name', itemByName);
  app.post('/api/users/:id/invite', (req: any, res: any) => res.status(202).json({ queued: true }));
}
