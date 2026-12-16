pub struct Cart {
    items: Vec<u32>,
}

impl Cart {
    pub fn total(&self) -> u32 {
        self.items.iter().sum()
    }
}

pub fn price(cart: &Cart) -> u32 {
    cart.total()
}

pub fn label() -> &'static str {
    "cart"
}

fn legacy() -> u32 {
    1
}
