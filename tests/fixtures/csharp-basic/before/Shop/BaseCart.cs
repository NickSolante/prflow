namespace Shop;

public abstract class BaseCart
{
    protected int Clamp(int value) => value < 0 ? 0 : value;
}
