//! verdict: javac 27.0.1.1 reject h=030b5020c9729cd1 compiler.err.incorrect.constructor.receiver.name@4:21 compiler.err.incorrect.constructor.receiver.type@6:15 compiler.err.incorrect.constructor.receiver.name@8:26
class Outer {
    class Inner {
        Inner(Outer this) { }
//~^ J07011 receiver-name-not-qualified-by-enclosing-class
        Inner(Inner Outer.this, int size) { }
//~^ J07011 receiver-type-not-enclosing-class
        Inner(Outer Inner.this, long size) { }
//~^ J07011 receiver-qualified-by-own-class
    }
}
