//! tests: J08034 reference-fits-a-candidate
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6ec90012b1f07c0e
// JLS 15.13: a constructor reference (`ClassType::new`) always resolves its
// qualifier in the type namespace, even when an enum constant, local variable,
// or field of the same name is in scope.
import java.util.function.Supplier;

class Document {
    Document(byte[] buf, int start, int len) {}
}

class Box {
    Box() {}
}

class Outer {
    static class Inner {
        Inner() {}
    }
}

enum RecordTypes {
    Document(1000, Document::new);

    @FunctionalInterface
    interface RecordConstructor {
        Document create(byte[] buf, int start, int len);
    }

    RecordTypes(int typeId, RecordConstructor ctor) {}
}

class ShadowedByLocalAndField {
    int Outer = 0;

    void check() {
        int Box = 1;
        Supplier<Box> s1 = Box::new;
        Supplier<Outer.Inner> s2 = Outer.Inner::new;
        s1.get();
        s2.get();
        int keep = Box + Outer;
        if (keep < 0) {
            throw new IllegalStateException();
        }
    }
}
