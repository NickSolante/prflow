export async function loadAdminUser(id: number) {
  const res = await fetch(`/api/admin/users/${id}`);
  return res.json();
}
