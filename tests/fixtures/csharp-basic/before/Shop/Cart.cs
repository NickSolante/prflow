using System;
using System.Collections.Generic;

namespace Shop;

public class Cart : BaseCart
{
    private const int Limit = 100;
    private readonly List<int> _items = new();

    public int Count => _items.Count;

    public int Total()
    {
        var sum = 0;
        foreach (var item in _items)
        {
            sum += item;
        }
        return sum;
    }

    public void Add(int value)
    {
        _items.Add(value);
    }
}
