export async function saveProfile(id: string, name: string) {
  return fetch(`/api/profile/${id}`, { method: 'PUT', body: JSON.stringify({ name }) });
}

export async function loadStats() {
  return (await fetch('/api/stats')).json();
}
