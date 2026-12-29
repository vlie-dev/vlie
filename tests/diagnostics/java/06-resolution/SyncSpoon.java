//! from: INRIA/spoon@2af77da2 spoon-dataflow
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bd0c3885edc69b75
// ===== file: library/flow/Analysis.java =====
// MODULE: :library ->
package flow;
public class Analysis {}
// ===== file: app/SyncSpoon.java =====
// MODULE: :app -> :library
import flow.Analysis;

class SyncSpoon {
    Analysis analysis;
}
