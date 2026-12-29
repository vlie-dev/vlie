//! tests: J30005 class-within-profile
//! release: 8
//! compilation: J33005 J33006 J33007
//! options: -profile compact2
//! verdict: javac 27.0.1.1 accept h=8a3043ab2f964f50 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0
import java.sql.Connection;
import java.util.List;

class NotInProfile_within_profile_negative {
    Connection connection;
    List<String> names;
    Class<?> c = java.util.ArrayList.class;
}
