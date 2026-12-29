//! tests: J06005 field-inherited-from-generic-local-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3ab69abc50559982
// A field a local class inherits from a generic local class has the type its
// `extends` clause's arguments give it (JLS 8.3, 4.5.2): `value` of `B<T>`
// through `C extends B<String>` is a `String`.
class LocalInheritedField {
    void m() {
        class B<T> {
            T value;
        }
        class C extends B<String> {}
        C c = new C();
        c.value = "text";
        int n = c.value.length();
    }
}
