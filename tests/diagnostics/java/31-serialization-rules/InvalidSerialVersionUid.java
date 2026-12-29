//! tests: J31002 uid-not-static-final-long
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=cac1611da43fdb24 compiler.warn.constant.SVUID@7:17 compiler.warn.improper.SVUID@7:17 compiler.warn.long.SVUID@13:30
import java.io.Serializable;

class Loose implements Serializable {
    static long serialVersionUID = 1L;
    //~^ J31002 uid-not-static-final-long
    //~^^ J31002 uid-not-static-final-long
}

class Narrow implements Serializable {
    private static final int serialVersionUID = 1;
    //~^ J31002 uid-not-static-final-long
}
