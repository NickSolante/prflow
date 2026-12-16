declare const client: { post(url: string, body: unknown): Promise<unknown> };

export async function loadUser(id: number) {
  return (await fetch(`/users/${id}`)).json();
}

export function addUser(name: string) {
  return client.post('/users', { name });
}
