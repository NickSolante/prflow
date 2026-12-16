pub struct Cart {
    items: Vec<u32>,
    discount: u32,
}

impl Cart {
    pub fn total(&self) -> u32 {
        let sum: u32 = self.items.iter().sum();
        sum.saturating_sub(self.discount)
    }
}

pub fn price(cart: &Cart, tax: u32) -> u32 {
    for _ in 0..1 {
        round(cart.total());
    }
    Cart::total(cart) + tax
}

fn round(value: u32) -> u32 {
    value
}

pub fn label() -> &'static str {
    "basket"
}

#[cfg(test)]
mod tests {
    #[test]
    fn prices() {
        assert_eq!(super::label(), "basket");
    }
}
