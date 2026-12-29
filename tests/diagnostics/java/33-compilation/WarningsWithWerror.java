//! tests: J33002 a-lint-warning-and-no-error
//! xlint: rawtypes
//! options: -Werror
//! compilation: J33002
//! verdict: javac 27.0.1.1 reject h=a626c705137c434d compiler.err.warnings.and.werror@0:0 compiler.warn.raw.class.use@9:5
import java.util.List;

class WarningsWithWerror {
    List l; //~ J09010
}
