//! tests: J11003 exact-reference-to-a-package-private-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ce6ed08105130c28
package p;

class PackagePrivateReference {
    public interface Element {}

    public interface Consumer<T> {
        void accept(T t);
    }

    public interface Query {
        <R> void forEach(Consumer<R> consumer);
    }

    public interface OtherQuery {
        <R> void forEachOther(Consumer<R> consumer);
    }

    void byElement(Element e) {}

    void one(Query q) {
        q.forEach(this::byElement);
    }

    void two(OtherQuery q) {
        q.forEachOther(this::byElement);
    }
}
