import { adminUsers } from './routes/adminUsers';
import { publicUsers } from './routes/publicUsers';

const prefixes = { admin: '/api/admin', public: '/api/public' };

export function mount(app: any) {
  app.use(prefixes.admin, adminUsers);
  app.use(prefixes.public, publicUsers);
}
