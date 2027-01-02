//! tests: J31002 uid-array-declarator
//! tests: J31005 array-return
//! tests: J31006 array-parameter
//! tests: J31007 persistent-fields-array-shape
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=3bceaef4e5fe8aeb compiler.warn.constant.SVUID@9:43 compiler.warn.long.SVUID@9:43 compiler.warn.serial.method.parameter.type@13:18 compiler.warn.serial.method.parameter.type@15:18 compiler.warn.serial.method.unexpected.return.type@17:20 compiler.warn.OSF.array.SPF@22:46
import java.io.*;
class SerialShape implements Serializable {
    private static final long other = 1L, serialVersionUID[] = {};
//~^ J31002 uid-array-declarator
//~^^ J31002 uid-array-declarator
    private static final ObjectStreamField serialPersistentFields[] = {};
    private void writeObject(ObjectOutputStream stream[]) {}
//~^ J31006 array-parameter
    private void readObject(ObjectInputStream... stream) {}
//~^ J31006 array-parameter
    private Object readResolve()[] { return null; }
//~^ J31005 array-return
}
class MatrixFields implements Serializable {
    private static final long serialVersionUID = 1L;
    private static final ObjectStreamField[] serialPersistentFields[] = {};
//~^ J31007 persistent-fields-array-shape
}
