//! tests: J06007 unknown-supertype-of-body-class
//! verdict: javac 27.0.1.1 reject h=dfa898d2f008d92b compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@8:27 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@10:31 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@12:36 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@14:29 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@17:32
// A local class's `extends` and `implements`, a local interface's `extends`
// and an anonymous class's creation name their supertypes where the class
// is declared, so a type that resolves to nothing there is reported.
class Holder {
    void method() {
        class Sub extends MissingSuper {}
//                        ^^^^^^^^^^^^ J06007 unknown-supertype-of-body-class
        class Impl implements MissingInterface {}
//                            ^^^^^^^^^^^^^^^^ J06007 unknown-supertype-of-body-class
        interface Extended extends MissingSuperInterface {}
//                                 ^^^^^^^^^^^^^^^^^^^^^ J06007 unknown-supertype-of-body-class
        class Later extends Declared {}
//                          ^^^^^^^^ J06007 unknown-supertype-of-body-class
        class Declared {}
        Object anonymous = new MissingBase() {};
//~^ J06007 unknown-supertype-of-body-class
    }
}
