export function checkout(order: Order) {
  validate(order);
  const subtotal = order.lines.reduce((sum, line) => sum + line.price, 0);
  const discount = subtotal > 100 ? subtotal * 0.1 : 0;
  const shipping = order.express ? 15 : 5;
  return charge(order, subtotal - discount + shipping);
}
