//! verdict: javac 27.0.1.1 reject h=913e3d05210f30ae compiler.err.local.cant.be.inst.static(-,kindname.class)@7:17 compiler.err.local.cant.be.inst.static(-,kindname.class)@11:24
class Factory {
    static void build(Object seed) {
        class Part {
            { seed.hashCode(); }
            static {
                new Part();
//~^ J07014 static-initializer-of-the-local-class
            }
            static Object copy() {
                return new Part();
//~^ J07014 static-method-of-the-local-class
            }
        }
    }
}
