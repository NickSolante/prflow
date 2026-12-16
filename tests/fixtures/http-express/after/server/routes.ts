import { listUsers } from './users';

export function register(app: any) {
  app.get('/api/users', listUsers);
  app.post('/api/users/:id/invite', (req: any, res: any) => res.status(202).json({ queued: true }));
}
