//! expect: none
//! verdict: javac 25.0.5 accept h=564c33003852d929
class Foo {
    void f(int x) {
        for (;;) { break; }
        target: { break target; }
        switch (x) { case 1: break; default: }
        while (x > 0) { continue; }
        return;
    }
}
