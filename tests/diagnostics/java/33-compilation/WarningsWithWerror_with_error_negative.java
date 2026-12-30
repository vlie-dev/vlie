//! tests: J33002 a-warning-beside-an-error
//! xlint: rawtypes
//! options: -Werror
//! verdict: javac 27.0.1.1 reject h=8e6b219e01faa85c compiler.warn.raw.class.use@8:5 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@9:13
import java.util.List;

class WarningsWithWerrorError {
    List l; //~ J09010
    int i = "s"; //~ J08001
}
