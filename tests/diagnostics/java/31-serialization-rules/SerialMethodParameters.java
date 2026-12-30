//! tests: J31006 wrong-parameters
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=482f2187cb1e8d90 compiler.warn.serial.method.parameter.type@8:18 compiler.warn.serial.method.one.arg@10:18 compiler.warn.serial.method.no.args@12:39 compiler.warn.serial.method.no.args@14:29
import java.io.*;

class Stream implements Serializable {
    private static final long serialVersionUID = 1L;
    private void writeObject(Object s) {}
    //~^ J31006 wrong-parameters
    private void readObject() {}
    //~^ J31006 wrong-parameters
    private void readObjectNoData(int x) {}
    //~^ J31006 wrong-parameters
    Object writeReplace(int a) { return this; }
    //~^ J31006 wrong-parameters
}
