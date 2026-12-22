package shop;

import java.util.ArrayList;
import java.util.List;

public class Cart extends BaseCart {
    private static final int LIMIT = 100;
    private final List<Integer> items = new ArrayList<>();

    public int total() {
        int sum = 0;
        for (int item : items) {
            sum += item;
        }
        return sum;
    }

    public void add(int value) {
        items.add(value);
    }
}
