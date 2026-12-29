//! tests: J04006 public-or-same-package-type-by-qualified-name
//! expect: none
//! verdict: javac 27.0.1.1 accept h=960ad25abb411787
// ===== file: shop/Cart.java =====
package shop;

public class Cart { }
// ===== file: shop/Item.java =====
package shop;

class Item {
    shop.Cart cart = new shop.Cart();
}
// ===== file: shop/Order.java =====
package shop;

class Order {
    shop.Item item;
}
// ===== file: app/App.java =====
package app;

class App {
    shop.Cart cart = new shop.Cart();
}
