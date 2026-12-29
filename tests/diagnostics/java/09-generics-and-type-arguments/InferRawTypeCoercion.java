//! expect: none
//! verdict: javac 27.0.1.1 accept h=2b77ad0be396c094
package test;

class Container<T> {
}

class RawTypeCoercion {
    void m() {
        // Raw type coercion: parameterized Container<String> is assignable to raw Container.
        Container raw = new Container<String>();
    }
}
