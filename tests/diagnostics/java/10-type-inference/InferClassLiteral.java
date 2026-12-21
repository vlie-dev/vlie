//! expect: none
//! verdict: javac 25.0.5 accept h=b5292d0212395749
package test;

class MyType {
}

class ClassLiteral {
    void m() {
        // Java .class literal should resolve to Class<T>, not Object.
        Class<MyType> c = MyType.class;
    }
}
