//! tests: J31007 private-static-final-array
//! expect: none
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=b7c1cdfdc34bc56e
import java.io.*;

class Fields implements Serializable {
    private static final long serialVersionUID = 1L;
    private static final ObjectStreamField[] serialPersistentFields = {
        new ObjectStreamField("a", int.class)
    };
    int a;
}
class Plain {
    static Object serialPersistentFields;
}
