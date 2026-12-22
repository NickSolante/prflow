package shop;

public abstract class BaseCart {
    protected int clamp(int value) {
        return Math.max(value, 0);
    }
}
