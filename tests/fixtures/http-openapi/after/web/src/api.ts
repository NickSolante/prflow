export async function loadAdminUser(id: number) {
  const res = await fetch(`/api/admin/users/${id}`);
  return { user: await res.json(), loadedAt: Date.now() };
}
