//! verdict: javac 27.0.1.1 accept h=bb0938abb437144d compiler.warn.sun.proprietary@3:13 compiler.warn.sun.proprietary@5:21
class T {
    sun.misc.Unsafe a;
//          ^^^^^^^ J30003 jdk-unsupported-type
    com.sun.nio.file.ExtendedOpenOption d;
//                  ^^^^^^^^^^^^^^^^^^^ J30003 jdk-unsupported-type
}
