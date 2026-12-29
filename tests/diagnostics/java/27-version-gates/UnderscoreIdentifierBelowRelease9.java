//! tests: J27017 underscore-identifier-at-release-8
//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 accept h=54fd24b6ffc22059 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.underscore.as.identifier@6:9 compiler.warn.underscore.as.identifier@10:16
class Underscores {
    int _ = 1;
    //~^ J27017 underscore-identifier-at-release-8

    int twice() {
        return _ * 2;
        //~^ J27017 underscore-identifier-at-release-8
    }
}
