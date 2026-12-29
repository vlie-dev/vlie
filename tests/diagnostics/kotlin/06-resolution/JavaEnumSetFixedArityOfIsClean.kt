//! expect: none
//! verdict: kotlinc 2.4.20 accept h=77e135a2bb6b5686
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: Options.java =====
import java.util.EnumSet;

public class Options {
    public enum Mode { READ, WRITE, SHARE }
    public enum Priority { LOW, HIGH }

    public Options(EnumSet<Mode> modes, EnumSet<Priority> priorities) {}
}
// ===== file: Use.kt =====
import java.util.EnumSet

fun options(): Options = Options(
    EnumSet.of(Options.Mode.READ, Options.Mode.WRITE, Options.Mode.SHARE),
    EnumSet.of(Options.Priority.LOW, Options.Priority.HIGH)
)
