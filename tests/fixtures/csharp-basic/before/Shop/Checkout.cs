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

        public int Price(Cart cart)
        {
            return cart.Total();
        }
    }
}
