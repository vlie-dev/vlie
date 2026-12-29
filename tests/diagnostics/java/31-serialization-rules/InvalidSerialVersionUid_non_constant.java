//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=d134861d6a6fe5ce compiler.warn.constant.SVUID@5:31
import java.io.Serializable;
class T implements Serializable {
    private static final long serialVersionUID = Integer.parseInt("0");
//                            ^^^^^^^^^^^^^^^^ J31002 non-constant-initializer
}
