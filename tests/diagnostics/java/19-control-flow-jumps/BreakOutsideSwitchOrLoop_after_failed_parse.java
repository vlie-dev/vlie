//! tests: J19001 after-failed-parse
//! tests: J19002 after-failed-parse
//! tests: J19003 after-failed-parse
//! tests: J19004 after-failed-parse
//! tests: J19005 after-failed-parse
//! tests: J19006 after-failed-parse
//! tests: J19007 after-failed-parse
//! xlint: fallthrough
//! verdict: javac 27.0.1.1 reject h=f9f211ff8d79ad58 compiler.err.initializer.must.be.able.to.complete.normally@13:5 compiler.err.ret.outside.meth@14:9 compiler.err.break.outside.switch.loop@22:13 compiler.err.cont.outside.loop@26:13 compiler.err.no.switch.expression@30:13 compiler.err.switch.expression.no.result.expressions@33:17 compiler.err.break.outside.switch.expression@35:25 compiler.warn.possible.fall-through.into.case@42:13 compiler.err.illegal.start.of.expr@52:21
// A jump is checked in a file whose parse failed, as javac checks it while
// it attributes the recovered tree.
class Jumps {
    {
        return;
//~^ J19006
//~^^^ J20002 return-in-initializer
    }

    int m(int i) {
        // Each jump ends its own block, so no statement follows it.
        if (i > 0) {
            break;
//~^ J19001
        }
        if (i > 1) {
            continue;
//~^ J19003
        }
        if (i > 2) {
            yield 1;
//~^ J19005
        }
        int a = switch (i) {
//~^ J20007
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
        return a;
    }

    // The failed parse is in another body, so the flow of the one above is
    // still judged.
    void broken() {
        int x = 1 + ;
//~^ J01008
    }
}
