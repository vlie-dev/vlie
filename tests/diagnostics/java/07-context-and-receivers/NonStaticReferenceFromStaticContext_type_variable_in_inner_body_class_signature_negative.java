//! tests: J07001 type-variable-in-static-body-class-signature
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f819925917cc9b31
// near miss: a local or anonymous class in an instance method is an inner
// class, so its signatures name the enclosing class's and the method's type
// variables (JLS 8.1.3); one in a static method still names the method's.
class Holder<T> {
    static <S> void inStaticMethod() {
        class Local {
            S field;
        }
    }

    <M> void inInstanceMethod() {
        class Local {
            T field;
            M other;
        }
        Object anonymous = new Object() {
            T field;
            M other;
        };
    }
}
