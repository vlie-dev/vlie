//! verdict: javac 27.0.1.1 reject h=4cf08b98dcbb6657 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@4:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:31 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:31 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:27
class L {
    void f(String s, int i, Integer boxed, Byte b) {
        switch (s) { case 1: break; }
//                        ^ J08001 case-label-inconvertible
        switch (i) { case "a": break; }
//                        ^^^ J08001 case-label-inconvertible
        switch (boxed) { case 'a': break; }
//                            ^^^ J08001 case-label-inconvertible
        switch (boxed) { case 1L: break; }
//                            ^^ J08001 case-label-inconvertible
        switch (b) { case 300: break; }
//                        ^^^ J08001 case-label-inconvertible
    }
}
