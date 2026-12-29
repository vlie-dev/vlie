//! tests: J08007 capture-bound-holds-a-capture
//! expect: none
//! verdict: javac 27.0.1.1 accept h=512fab2776edf0ff
// The capture of `AbstractProject<?, ?>` for the F-bounded `<P extends
// AbstractProject<P, R>, R extends AbstractBuild<P, R>>` bounds `R`'s capture
// by `AbstractBuild<CAP of P, ?>`. Judging a cast, a capture in that bound
// reads as the wildcard it stands for, as javac's rewriter visits it, so
// `MatrixBuild` is no argument provably distinct from it (jenkins'
// `FingerprinterTest`).
class CaptureInBound {
    abstract static class AbstractProject<P extends AbstractProject<P, R>, R extends AbstractBuild<P, R>> {}

    abstract static class AbstractBuild<P extends AbstractProject<P, R>, R extends AbstractBuild<P, R>> {}

    static class MatrixProject extends AbstractProject<MatrixProject, MatrixBuild> {}

    static class MatrixBuild extends AbstractBuild<MatrixProject, MatrixBuild> {}

    static class FreeStyleProject extends AbstractProject<FreeStyleProject, FreeStyleBuild> {}

    static class FreeStyleBuild extends AbstractBuild<FreeStyleProject, FreeStyleBuild> {}

    void add(AbstractProject<?, ?> project) {
        if (project instanceof MatrixProject) {
            MatrixProject matrix = (MatrixProject) project;
        } else {
            FreeStyleProject free = (FreeStyleProject) project;
        }
    }
}
