//! tests: J28023 import-does-not-resolve
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=9e93467febfdde00 compiler.err.doesnt.exist@4:16 compiler.err.dc.ref.not.found@7:18 compiler.err.dc.ref.not.found@7:32 compiler.err.dc.ref.not.found@7:52
import com.nope.Gone;
//~^ J03001

/** Holds {@link Gone}, {@link Missing} and {@link Gone#run}. */
class UnresolvedDocReferenceImport {}
