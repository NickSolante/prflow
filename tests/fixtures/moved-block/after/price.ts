export function price(order: Order) {
    const subtotal = order.lines.reduce((sum, line) => sum + line.price, 0);
    const discount = subtotal > 100 ? subtotal * 0.1 : 0;
    const shipping = order.express ? 15 : 5;
    return subtotal - discount + shipping;
}
