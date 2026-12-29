//! verdict: javac 27.0.1.1 reject h=a605599ffeaaae6a compiler.err.wrong.number.type.args@3:14
import java.util.Map;
class T { Map<String> m; }
//        ^^^^^^^^^^^ J09004 jdk-generic-type
