//! tests: J09017 anonymous-class-generic-member
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=df73a41071944a66 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@23:29 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@23:36
class Ref<T> {}

class Inv<T> {}

class Loc<T> {}

class Scanner {
    void scan() {}
}

@SuppressWarnings("rawtypes")
class Generator {
    // Condition: an anonymous class's own generic method, called
    // unqualified from its other method with a raw argument (spoon's
    // `CloneVisitorGenerator`).
    void run(Ref<String> r) {
        new Scanner() {
            @Override
            void scan() {
                Loc l = make(r, raw());
                //~^ J09017 anonymous-class-generic-member
                //~^^ J09011 invocation-argument
                Loc typed = make(r, new Inv<String>());
            }

            private <T> Loc<T> make(Ref<T> ref, Inv<T> inv) {
                return null;
            }

            private Inv raw() {
                return null;
            }
        };
    }
}
