package shop;

import java.util.ArrayList;
import java.util.List;

public class Cart extends BaseCart {
    private static final int LIMIT = 500;
    private final List<Integer> items = new ArrayList<>();

    public int total() {
        int sum = 0;
        for (int item : items) {
            sum += Math.min(item, Cart.LIMIT);
        }
        return clamp(sum);
    }

    public void add(int value) {
        if (value > 0) {
            items.add(value);
        }
    }
}
