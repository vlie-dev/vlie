//! tests: J01025 field-with-initializer-or-in-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1c6ce6f355f16786
interface J {
    int x = 1, y = 2;
    int[] a = {}, b[] = {};
    void m();

    class Nested {
        int f;
    }
}

@interface A {
    int v = 0;
    int w();
}

class C {
    int f, g;

    interface Inner {
        String S = "";
    }
}
