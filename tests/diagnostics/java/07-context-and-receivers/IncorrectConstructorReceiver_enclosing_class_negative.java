//! tests: J07011 receiver-of-the-enclosing-class
//! tests: J07010 inner-class-constructor-receiver
//! expect: none
//! verdict: javac 27.0.1.1 accept h=23d7b86faf29d45e
class Outer {
    class Inner {
        Inner(Outer Outer.this) { }

        class Deep {
            Deep(Outer.Inner Outer.Inner.this) { }
            Deep(Inner Inner.this, int size) { }
        }
    }

    void build() {
        class Local {
            Local(Outer Outer.this) { }
        }
    }
}
