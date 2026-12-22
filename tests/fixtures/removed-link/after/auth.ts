export function checkPermission(user: string) {
  return user === "admin" || user === "owner";
}

export function audit(user: string) {
  console.log(user);
}
