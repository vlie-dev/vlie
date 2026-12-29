//! tests: J06005 anonymous-subclass-of-generic-local-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=94df5bd14109cc13
// An anonymous class's method inherited from a generic local class is typed
// with the type arguments of the class instance creation (JLS 15.9.5,
// 4.5.2): `get()` of `B<T>` in `new B<String>() {}` is a `String`.
class LocalAnonymousSubclass {
    void m() {
        abstract class B<T> {
            abstract T get();

            T orElse(T other) {
                T value = get();
                return value == null ? other : value;
            }
        }
        B<String> b = new B<String>() {
            @Override
            String get() {
                return "text";
            }
        };
        int n = b.get().length();
        n += new B<String>() {
            @Override
            String get() {
                return null;
            }
        }.orElse("other").length();
    }
}
