//! tests: J30002 deprecated-class-imported-below-release-9
//! release: 8
//! xlint: deprecation
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 accept h=1b251ff54e9dc20c compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.has.been.deprecated@6:15 compiler.warn.has.been.deprecated@8:15
import java.io.LineNumberInputStream;
//~^ J30002 deprecated-class-imported-below-release-9
import java.io.StringBufferInputStream;
//~^ J30002 deprecated-class-imported-below-release-9
import java.io.InputStream;
import java.io.*;

@SuppressWarnings("deprecation")
class Use {
    LineNumberInputStream lines;
    StringBufferInputStream text;
    InputStream in;
}
