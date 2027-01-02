//! tests: J01066 mixed-style
//! tests: J06007 missing-type-name
//! verdict: javac 27.0.1.1 reject h=b0299f190805d607 compiler.err.invalid.lambda.parameter.declaration(compiler.misc.implicit.and.explicit.not.allowed,-)@8:21 compiler.err.invalid.lambda.parameter.declaration(compiler.misc.implicit.and.explicit.not.allowed,-)@10:21 compiler.err.invalid.lambda.parameter.declaration(compiler.misc.implicit.and.explicit.not.allowed,-)@12:21 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@12:22
interface IntTask { int run(Object x, int n); }
class LocalTypeNames<T> {
    void f() {
        class Local {}
        IntTask a = (T, int x) -> 0;
//~^ J01066 mixed-style
        IntTask b = (int x, Local) -> 0;
//~^ J01066 mixed-style
        IntTask c = (Missing, int x) -> 0;
//~^ J01066 mixed-style
//~^^ J06007 missing-type-name
    }
}
