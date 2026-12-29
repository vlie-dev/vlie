//! tests: J30005 class-of-a-static-or-on-demand-import
//! release: 8
//! compilation: J33005 J33006 J33007
//! options: -profile compact1
//! verdict: javac 27.0.1.1 reject h=f05b8cc0466f46cc compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.not.in.profile@6:23 compiler.err.not.in.profile@9:16
import static java.awt.Frame.NORMAL;
//~^ J30005 class-of-a-static-or-on-demand-import
import java.awt.*;
import java.awt.Frame.*;
//~^ J30005 class-of-a-static-or-on-demand-import
import java.util.List;

class NotInProfile_imports {
    int x = NORMAL;
    List<String> names;
}
