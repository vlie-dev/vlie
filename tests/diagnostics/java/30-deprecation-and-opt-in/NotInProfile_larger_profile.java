//! tests: J30005 class-of-a-larger-compact-profile
//! release: 8
//! compilation: J33005 J33006 J33007
//! options: -profile compact1
//! verdict: javac 27.0.1.1 reject h=98035ea667782811 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.not.in.profile@6:16 compiler.err.not.in.profile@10:5
import java.sql.Connection;
//~^ J30005 class-of-a-larger-compact-profile

class NotInProfile_larger_profile {
    Connection connection;
    //~^ J30005 class-of-a-larger-compact-profile
}
