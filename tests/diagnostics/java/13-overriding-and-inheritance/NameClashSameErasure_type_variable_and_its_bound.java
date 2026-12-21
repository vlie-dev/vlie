//! verdict: javac 25.0.5 reject h=fe5f73ab6cf49f9d compiler.err.name.clash.same.erasure@5:10
class Clash<T> {
    void put(T value) {}

    void put(Object value) {}
      // ^^^ J13009 type-variable-and-its-bound
}
