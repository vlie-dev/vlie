//! tests: J09013 constructor-of-raw-type
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=68be19220efce480 compiler.warn.unchecked.call.mbr.of.raw.type@20:14 compiler.warn.unchecked.call.mbr.of.raw.type@25:14 compiler.warn.unchecked.call.mbr.of.raw.type@33:14 compiler.warn.unchecked.call.mbr.of.raw.type@41:20 compiler.warn.unchecked.call.mbr.of.raw.type@43:36
import java.util.AbstractMap;

// A constructor whose parameters name the class's type variable or have
// type arguments, invoked by `super(...)` in a class that extends its class
// raw, by a raw creation and by a raw anonymous class creation.
class Box<T> {
    Box(Class<T> c) {}

    Box(String s) {}

    Box(int i, T t) {}
}

@SuppressWarnings("rawtypes")
class RawSub extends Box {
    RawSub() {
        super(String.class);
        //~^ J09013 constructor-of-raw-type
    }

    RawSub(int i) {
        super(i, "x");
        //~^ J09013 constructor-of-raw-type
    }
}

@SuppressWarnings({"rawtypes", "serial"})
class Entry extends AbstractMap.SimpleEntry {
    Entry() {
        super(null, null);
        //~^ J09013 constructor-of-raw-type
    }
}

@SuppressWarnings("rawtypes")
class Creations {
    void m() {
        Object a = new Box(String.class);
        //~^ J09013 constructor-of-raw-type
        Object c = new Box(1, "x") {};
        //~^ J09013 constructor-of-raw-type
    }
}
