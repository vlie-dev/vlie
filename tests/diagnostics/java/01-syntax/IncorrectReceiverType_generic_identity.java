//! tests: J01097 generic-receiver-type
//! tests: J07011 generic-constructor-receiver
//! verdict: javac 27.0.1.1 reject h=a94ca25c563d6986 compiler.err.incorrect.receiver.type@5:14 compiler.err.incorrect.receiver.type@7:26 compiler.err.incorrect.receiver.type@11:37 compiler.err.incorrect.receiver.type@13:34 compiler.err.incorrect.receiver.type@16:44 compiler.err.incorrect.constructor.receiver.type@18:20
class Outer<T> {
    void raw(Outer this) {}
//~^ J01097 generic-receiver-type
    <T> void shadow(Outer<T> this) {}
//~^ J01097 generic-receiver-type
    class Inner<U> {
        void good(Outer<T>.Inner<U> this) {}
        void bad(Outer<String>.Inner<U> this) {}
//~^ J01097 generic-receiver-type
        void rawOuter(Outer.Inner<U> this) {}
//~^ J01097 generic-receiver-type
        void inherited(Sub<T>.Inner<U> this) {}
        void badInherited(Sub<String>.Inner<U> this) {}
//~^ J01097 generic-receiver-type
        Inner(Outer<String> Outer.this) {}
//~^ J07011 generic-constructor-receiver
    }
}
class Sub<X> extends Outer<X> {}
