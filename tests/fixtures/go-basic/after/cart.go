package shop

type Cart struct {
	Items    []int
	Discount int
}

func (c *Cart) Total() int {
	sum := 0
	for _, i := range c.Items {
		sum += i
	}
	return clamp(sum - c.Discount)
}

func clamp(v int) int {
	if v < 0 {
		return 0
	}
	return v
}

func Price(c *Cart, tax int) int {
	return c.Total() + tax
}
