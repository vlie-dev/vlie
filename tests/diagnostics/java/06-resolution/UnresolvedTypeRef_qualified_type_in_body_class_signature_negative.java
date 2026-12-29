//! tests: J06007 qualified-types-in-body-class-signature-resolve
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8f80acfb9d184901
// Qualified types in a local or anonymous class's signature that name a
// member type of a class in scope, of an imported class, of a package's
// class, or of a type variable's bound, through the bound's supertypes too.
import java.util.Map;

class Holder<T extends Holder.Base> {
    static class Base {
        static class Nested {}
    }

    static class Sub extends Base {}

    void method() {
        class Local<G extends Sub> {
            class Member {
                class Deep {}
            }

            java.util.Map.Entry<String, String> packaged;
            Map.Entry<String, String> imported;
            Base.Nested enclosing;
            Holder.Base.Nested outer;
            Member.Deep own;
            T.Nested enclosingVariable;
            G.Nested ownVariableThroughSupertype;

            <M extends Holder.Base> M.Nested methodVariable() {
                return null;
            }
        }
        Object anonymous = new Object() {
            Base.Nested enclosing;
            T.Nested variable;
        };
    }
}
