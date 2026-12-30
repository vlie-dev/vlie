//! tests: J24011 qualified-class-creation
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=71fa6f9e87079350 compiler.warn.possible.this.escape@15:27 compiler.warn.possible.this.escape@24:27
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/QualifiedNew.java =====
package p;

public class QualifiedNew {
    public QualifiedNew() {
        Registry.add(this.new PrivateInner());
        //~^ J24011 qualified-class-creation
    }

    public QualifiedNew(int n) {
        Registry.add(new PrivateInner());
    }

    public QualifiedNew(long n) {
        Registry.add(this.new PublicInner());
        //~^ J24011 qualified-class-creation
    }

    private class PrivateInner {
        PrivateInner() {}
    }

    public class PublicInner {
        public PublicInner() {}
    }
}
