export const fetchUser = (id: string) => fetch(`/api/users/${id}`);
export const createUser = (name: string) => api.post('/api/Users', name);
export const listOrders = () => api.get('/api/orders');
