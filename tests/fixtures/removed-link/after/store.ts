import { audit } from "./auth";

export function save(user: string, doc: string) {
  write(doc);
  audit(user);
}

export function remove(user: string) {
  audit(user.trim());
  write("");
}

export function write(doc: string) {
  localStorage.setItem("doc", doc.trim());
}
