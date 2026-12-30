//! verdict: javac 27.0.1.1 reject h=955bade9a87eb92c compiler.err.doesnt.exist@2:14 compiler.err.try.without.catch.finally.or.resource.decls@6:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:22
import absent.Widget;
//~^ J03001
class Stages {
    void f() {
        try {}
//      ^^^ J01068 beside-later-stage-errors
        int number = true;
//~^ J08001
    }
}
