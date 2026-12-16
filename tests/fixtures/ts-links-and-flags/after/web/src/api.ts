declare const client: { get(url: string): Promise<unknown>; post(url: string, body: unknown): Promise<unknown> };

export function fetchUser(id: number) {
  const path = `/api/users/${id}`;
  return client.get(`/api/users/${id}`).then((u) => ({ path, u }));
}
