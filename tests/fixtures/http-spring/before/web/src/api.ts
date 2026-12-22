export const fetchUser = (id: string) => fetch(`/api/users/${id}`);
export const createUser = (name: string) => api.post('/api/users', name);
export const deleteUser = (id: string) => api.delete(`/api/users/${id}`);
