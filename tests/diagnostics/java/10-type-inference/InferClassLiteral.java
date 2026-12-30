//! expect: none
//! verdict: javac 27.0.1.1 accept h=b5292d0212395749
package test;

class MyType {
}

class ClassLiteral {
    void m() {
        // Java .class literal should resolve to Class<T>, not Object.
        Class<MyType> c = MyType.class;
    }
}
