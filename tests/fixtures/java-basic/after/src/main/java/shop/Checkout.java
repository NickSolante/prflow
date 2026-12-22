package shop;

public class Checkout {
    private final PriceRule rule;

    public Checkout(PriceRule rule) {
        this.rule = rule;
    }

    public int price(Cart cart, int tax) {
        cart.add(tax);
        return rule.apply(cart.total());
    }

    public static Checkout flat() {
        return new Checkout(new Flat());
    }

    record Flat() implements PriceRule {
        @Override
        public int apply(int sum) {
            return sum;
        }
    }
}
