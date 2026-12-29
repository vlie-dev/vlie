//! verdict: javac 27.0.1.1 reject h=ebb7422ac5a5fc16 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@4:27 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@6:27 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@8:27 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@10:27
class L {
    void f(byte b, char c, int i) {
        switch (b) { case 300: break; }
//                        ^^^ J08002 case-label-out-of-range
        switch (c) { case -1: break; }
//                        ^^ J08002 case-label-out-of-range
        switch (i) { case 1L: break; }
//                        ^^ J08002 case-label-out-of-range
        switch (b) { case -129: break; }
//                        ^^^^ J08002 case-label-out-of-range
    }
}
