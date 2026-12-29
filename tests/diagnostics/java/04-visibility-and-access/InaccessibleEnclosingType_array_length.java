//! verdict: javac 27.0.1.1 reject h=14a8c03b91ea39f3 compiler.err.not.def.access.class.intf.cant.access@16:26
// ===== file: shop/Cart.java =====
package shop;

public class Cart {
    class Line { }
    public Line[] lines;
}
// ===== file: app/App.java =====
package app;

import shop.Cart;

class App {
    int count(Cart cart) {
        return cart.lines.length;
//~^ J04004 array-of-inaccessible-element-class
    }
}
