//! tests: J30005 compilation-without-profile
//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 accept h=de8f8459e6e94c24 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0
import java.awt.Frame;

class NotInProfile_no_profile_negative {
    Frame f;
    int x = java.awt.Frame.NORMAL;
}
