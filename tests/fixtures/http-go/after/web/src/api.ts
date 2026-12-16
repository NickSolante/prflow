declare const client: { post(url: string, body: unknown): Promise<unknown> };

export async function loadUser(id: number) {
  return (await fetch(`/users/${id}?full=1`)).json();
}

export function addUser(name: string, admin: boolean) {
  return client.post('/users', { name, admin });
}
