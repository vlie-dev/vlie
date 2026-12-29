//! tests: J33002 a-warning-without-werror
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=0d598df4284c8f30 compiler.warn.raw.class.use@7:5
import java.util.List;

class WarningsWithoutWerror {
    List l; //~ J09010
}
