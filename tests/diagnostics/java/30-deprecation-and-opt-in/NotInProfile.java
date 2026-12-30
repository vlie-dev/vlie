//! tests: J30005 class-outside-profile
//! release: 8
//! compilation: J33005 J33006 J33007
//! options: -profile compact1
//! verdict: javac 27.0.1.1 reject h=9dbab8bfc9750946 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.not.in.profile@6:16 compiler.err.not.in.profile@10:26 compiler.err.not.in.profile@12:5 compiler.err.not.in.profile@14:20 compiler.err.not.in.profile@16:28 compiler.err.not.in.profile@20:9 compiler.err.not.in.profile@22:25 compiler.err.not.in.profile@24:17
import java.awt.Frame;
//~^ J30005 class-outside-profile

class NotInProfile {
    Class<?> c = java.awt.Frame.class;
    //~^ J30005 class-outside-profile
    Frame f;
    //~^ J30005 class-outside-profile
    java.util.List<Frame> l;
    //~^ J30005 class-outside-profile
    Object o = new java.awt.Frame();
    //~^ J30005 class-outside-profile

    void m() {
        Frame g = null;
        //~^ J30005 class-outside-profile
        int x = java.awt.Frame.NORMAL;
        //~^ J30005 class-outside-profile
        java.awt.Frame.getFrames();
        //~^ J30005 class-outside-profile
    }
}
