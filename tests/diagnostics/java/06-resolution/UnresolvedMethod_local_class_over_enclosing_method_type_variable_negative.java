//! tests: J06005 local-class-over-enclosing-method-type-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b37fc442367fffa8
// A generic local class whose members also name the type variable of the
// method declaring it substitutes only its own type variables through a
// subclass's `extends` clause (JLS 4.5.2, 6.4.1): `held()` stays the method's
// `T`, read through its bound, and `other()` becomes an `Integer`.
class LocalCapturedTypeVariable {
    <T extends CharSequence> int m(T text) {
        class B<U> {
            T held() {
                return text;
            }

            U other() {
                return null;
            }
        }
        class C extends B<Integer> {}
        T held = new C().held();
        return held.length() + new C().other().intValue();
    }
}
