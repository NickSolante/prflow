package shop;

public class Checkout {
    private final PriceRule rule;

    public Checkout(PriceRule rule) {
        this.rule = rule;
    }

    public int price(Cart cart) {
        return cart.total();
    }
}
