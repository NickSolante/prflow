namespace Shop
{
    public interface IPriceRule
    {
        int Apply(int sum);
    }

    public class Checkout
    {
        private readonly IPriceRule _rule;

        public Checkout(IPriceRule rule)
        {
            _rule = rule;
        }

        public int Price(Cart cart, int tax)
        {
            cart.Add(tax);
            return _rule.Apply(cart?.Total() ?? 0);
        }

        public static Checkout Flat() => new Checkout(new FlatRule());

        public struct FlatRule : IPriceRule
        {
            public int Apply(int sum) => sum;
        }
    }
}
