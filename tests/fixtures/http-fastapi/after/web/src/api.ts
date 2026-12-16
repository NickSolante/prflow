declare const client: { get(url: string): Promise<unknown>; post(url: string, body: unknown): Promise<unknown> };

export function fetchUser(id: number) {
  return client.get(`/api/users/${id}?expand=teams`);
}

export function createUser(name: string, email: string) {
  return client.post('/api/users', { name, email });
}
