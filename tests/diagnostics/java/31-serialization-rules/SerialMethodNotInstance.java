//! tests: J31004 static-or-abstract-serial-method
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=c81c33d7142df578 compiler.warn.serial.method.static@8:25 compiler.warn.serial.method.static@10:25 compiler.warn.serial.concrete.instance.method@12:19 compiler.warn.serial.concrete.instance.method@14:21
import java.io.*;

abstract class Stream implements Serializable {
    private static final long serialVersionUID = 1L;
    private static void readObject(ObjectInputStream s) {}
    //~^ J31004 static-or-abstract-serial-method
    private static void readObjectNoData() {}
    //~^ J31004 static-or-abstract-serial-method
    static Object readResolve() { return null; }
    //~^ J31004 static-or-abstract-serial-method
    abstract Object writeReplace();
    //~^ J31004 static-or-abstract-serial-method
}
