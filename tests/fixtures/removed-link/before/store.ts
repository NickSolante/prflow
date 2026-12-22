import { audit, checkPermission, legacyCheck } from "./auth";

export function save(user: string, doc: string) {
  if (!checkPermission(user)) return;
  legacyCheck(user);
  audit(user);
  write(doc);
}

export function remove(user: string) {
  audit(user);
  write("");
}

export function write(doc: string) {
  localStorage.setItem("doc", doc);
}
