//! tests: J24002 superinterface-and-inner-references
//! verdict: javac 27.0.1.1 reject h=219c624374eba051 compiler.err.cant.ref.before.ctor.called@18:20 compiler.err.cant.ref.before.ctor.called@23:34 compiler.err.cant.ref.before.ctor.called@46:33 compiler.err.cant.ref.before.ctor.called@50:44 compiler.err.cant.ref.before.ctor.called@52:23
import java.util.function.Supplier;

interface Greet {
    default int greet() { return 1; }
    class StaticMember {}
}

class Base {
    Base(Object value) {}
}

class EarlySuperinterfaceAndInner extends Base implements Greet {
    class OwnInner {}

    EarlySuperinterfaceAndInner() {
        super(Greet.super.greet());
        //~^ J24002 superinterface-and-inner-references
    }

    EarlySuperinterfaceAndInner(int tag) {
        Supplier<OwnInner> ref = OwnInner::new;
        //~^ J24002 superinterface-and-inner-references
        super(ref);
    }

    EarlySuperinterfaceAndInner(String safe) {
        {
            class OwnInner {}
            new OwnInner();
        }
        super(new StaticMember());
    }

    void localHierarchy() {
        interface LocalGreet {
            default int ping() { return 2; }
        }
        class LocalParent {
            class LocalInner {}
            LocalParent(Object value) {}
        }
        class LocalChild extends LocalParent implements LocalGreet {
            LocalChild() {
                super(LocalGreet.super.ping());
                //~^ J24002 superinterface-and-inner-references
            }
            LocalChild(int tag) {
                Supplier<LocalInner> ref = LocalInner::new;
                //~^ J24002 superinterface-and-inner-references
                super(new LocalInner());
                //~^ J24002 superinterface-and-inner-references
            }
        }
    }
}
