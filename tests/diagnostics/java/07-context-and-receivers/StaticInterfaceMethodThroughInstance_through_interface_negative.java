//! tests: J07017 static-interface-method-through-the-interface
//! expect: none
//! verdict: javac 27.0.1.1 accept h=dfdfe35c7a51c0b9
class Client {
    interface Codec {
        static Codec plain() { return null; }
        default Codec copy() { return plain(); }
    }

    static class Base {
        static void reset() { }
    }

    void use(Codec codec, Base base) {
        Codec.plain();
        codec.copy();
        base.reset();
    }
}
