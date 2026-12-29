//! verdict: javac 27.0.1.1 reject h=a50dac199571df4a compiler.err.illegal.static.intf.meth.call@8:20
class Client {
    interface Codec {
        static Codec plain() { return null; }
    }

    void use(Codec codec) {
        codec.plain();
//~^ J07017 static-interface-method-through-a-parameter
    }
}
