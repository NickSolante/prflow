export function checkPermission(user: string) {
  return user === "admin";
}

export function audit(user: string) {
  console.log(user);
}

export function legacyCheck(user: string) {
  return user !== "";
}
