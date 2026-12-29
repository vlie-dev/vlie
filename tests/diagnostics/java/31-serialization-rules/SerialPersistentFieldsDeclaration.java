//! tests: J31007 ineffective-serial-persistent-fields
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=fb8909138d277ab8 compiler.warn.improper.SPF@8:38 compiler.warn.OSF.array.SPF@13:33 compiler.warn.SPF.null.init@13:58 compiler.warn.SPF.null.init@19:71
import java.io.*;

class Loose implements Serializable {
    private static final long serialVersionUID = 1L;
    static final ObjectStreamField[] serialPersistentFields = {};
    //~^ J31007 ineffective-serial-persistent-fields
}
class Wrong implements Serializable {
    private static final long serialVersionUID = 1L;
    private static final Object serialPersistentFields = null;
    //~^ J31007 ineffective-serial-persistent-fields
    //~^^ J31007 ineffective-serial-persistent-fields
}
class Empty implements Serializable {
    private static final long serialVersionUID = 1L;
    private static final ObjectStreamField[] serialPersistentFields = null;
    //~^ J31007 ineffective-serial-persistent-fields
}
