//! tests: J19001 after-failed-parse
//! tests: J19002 after-failed-parse
//! tests: J19003 after-failed-parse
//! tests: J19004 after-failed-parse
//! tests: J19005 after-failed-parse
//! tests: J19006 after-failed-parse
//! tests: J19007 after-failed-parse
//! xlint: fallthrough
//! verdict: javac 27.0.1.1 reject h=137699de5a66a67e compiler.err.initializer.must.be.able.to.complete.normally@13:5 compiler.err.ret.outside.meth@14:9 compiler.err.break.outside.switch.loop@20:9 compiler.err.cont.outside.loop@22:9 compiler.err.no.switch.expression@24:9 compiler.err.unreachable.stmt@26:13 compiler.err.switch.expression.no.result.expressions@26:17 compiler.err.break.outside.switch.expression@27:25 compiler.warn.possible.fall-through.into.case@34:13 compiler.err.illegal.start.of.expr@38:21
// javac checks jumps while it attributes, which it never does once the
// parse failed.
class Jumps {
    {
        return;
//~^ J19006
//~^^^ J20002 return-in-initializer
    }

    int m(int i) {
        break;
//~^ J19001
        continue;
//~^ J19003
        yield 1;
//~^ J19005
        int a = switch (i) {
            case 1 -> { break; }
//~^ J19002
            default -> { for (;;) { continue; } }
        };
        switch (i) {
            case 1:
                i++;
            case 2:
//~^ J19007
                i--;
        }
        int x = 1 + ;
//~^ J01008
        return a;
    }
}
