//! verdict: javac 27.0.1.1 reject h=f1d4088eaa9a9423 compiler.err.not.def.public.cant.access@10:27 compiler.err.not.def.public.cant.access@12:9
// ===== file: shop/Cart.java =====
package shop;

class Cart { }
// ===== file: app/App.java =====
package app;

class App {
    Object cart = new shop.Cart();
//~^ J04006 package-private-type-by-qualified-name
    shop.Cart field;
//~^ J04006 package-private-type-by-qualified-name
}
