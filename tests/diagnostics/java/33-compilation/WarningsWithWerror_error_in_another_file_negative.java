//! tests: J33002 a-warning-beside-an-error-in-another-file
//! xlint: rawtypes
//! options: -Werror
//! verdict: javac 27.0.1.1 reject h=8a5161215ec8bd6c compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@11:13 compiler.warn.raw.class.use@17:5
// The error and the warning sit in different files of one compilation, the
// error's first, so the error stops `-Werror` from failing the build on the
// warning. Only the last file is analyzed for carets; the compilation's
// `-Werror` judgment weighs both files.
// ===== file: Broken.java =====
class Broken {
    int i = "s"; // J08001, which the compilation weighs
}
// ===== file: Warned.java =====
import java.util.List;

class Warned {
    List l; //~ J09010
}
