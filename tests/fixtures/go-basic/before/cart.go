package shop

type Cart struct {
	Items []int
}

func (c *Cart) Total() int {
	sum := 0
	for _, i := range c.Items {
		sum += i
	}
	return sum
}

func Price(c *Cart) int {
	return c.Total()
}
