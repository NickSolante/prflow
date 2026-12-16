declare const client: { post(url: string, body: unknown): Promise<unknown> };

export async function loadUsers() {
  const res = await fetch('/api/users');
  return res.json();
}

export function inviteUser(id: number) {
  return client.post(`/api/users/${id}/invite`, {});
}
