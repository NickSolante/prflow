export async function saveProfile(id: string, name: string, bio = '') {
  return fetch(`/api/profile/${id}`, { method: 'PUT', body: JSON.stringify({ name, bio }) });
}

export async function loadStats() {
  return (await fetch('/api/stats?window=7d')).json();
}
