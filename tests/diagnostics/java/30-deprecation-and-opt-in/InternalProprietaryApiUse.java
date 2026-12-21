//! verdict: javac 25.0.5 accept h=bb0938abb437144d compiler.warn.sun.proprietary@3:13 compiler.warn.sun.proprietary@5:21
class T {
    sun.misc.Unsafe a;
//          ^^^^^^^ J30003 jdk-unsupported-type
    com.sun.nio.file.ExtendedOpenOption d;
//                  ^^^^^^^^^^^^^^^^^^^ J30003 jdk-unsupported-type
}
