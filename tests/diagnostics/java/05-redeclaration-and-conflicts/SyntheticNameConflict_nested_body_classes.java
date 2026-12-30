//! tests: J05016 nested-body-class-capture
//! verdict: javac 27.0.1.1 reject h=3c649768d614488a compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@7:9 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@10:13 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@15:35 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@21:41 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@29:5
class Outer {
    int field;
    static class Holder { Outer this$0; }
    void run() {
        class Local extends Holder {
//      ^^^^^ J05016 nested-body-class-capture
            static class Base { Local this$1; }
            class Deep extends Base {
//          ^^^^^ J05016 nested-body-class-capture
                Object capture = Outer.this;
            }
            Object make() {
                return new Base() {
//                                ^ J05016 nested-body-class-capture
                    int capture = field;
                };
            }
        }
        Object anonymous = new Holder() {
//                                      ^ J05016 nested-body-class-capture
            class Deep { int capture = field; }
        };
        class Unused extends Holder {
            class Deep { Object capture = Unused.this; }
        }
    }
    class Inner extends Holder {
//  ^^^^^ J05016 nested-body-class-capture
        class Deep { Deep() { Object capture = Outer.this; } }
    }
    class Unused extends Holder {
        void run() {
            Object anonymous = new Object() {
                Object capture = Unused.this;
            };
        }
    }
}
