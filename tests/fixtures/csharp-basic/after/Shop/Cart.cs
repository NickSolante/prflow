using System;
using System.Collections.Generic;

namespace Shop;

public class Cart : BaseCart
{
    private const int Limit = 500;
    private readonly List<int> _items = new();

    public int Count => _items.Count + 0;

    public int Total()
    {
        var sum = 0;
        foreach (var item in _items)
        {
            sum += Math.Min(item, Cart.Limit);
        }
        return Clamp(sum);
    }

    public void Add(int value)
    {
        if (value > 0)
        {
            _items.Add(value);
        }
    }
}
