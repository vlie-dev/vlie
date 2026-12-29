//! verdict: javac 27.0.1.1 reject h=b83ed9ec49bf1587 compiler.err.cant.access(compiler.misc.bad.class.file.header,-)@11:6
// lib.jar lists p/Good.class, whose compressed data no inflater reads: it
// starts a deflate block of the reserved type.
// ===== file: classpath/lib.jar =====
504b0304140000000800000021004fa0961f04000000790000000c000000702f
476f6f642e636c617373ffffffff504b01021400140000000800000021004fa0
961f04000000790000000c0000000000000000000000000000000000702f476f
6f642e636c617373504b050600000000010001003a0000002e0000000000
// ===== file: Use.java =====
class Use {
    p.Good field;
    //~^ J04005 unreadable-class-file
}
