import { price } from "./price";

export function checkout(order: Order) {
  validate(order);
  return charge(order, price(order));
}
