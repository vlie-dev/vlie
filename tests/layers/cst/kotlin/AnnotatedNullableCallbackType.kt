// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

@Target(AnnotationTarget.TYPE)
annotation class Ui(val label: String = "")
fun callbacks(
    plain: @Ui () -> Unit,
    optional: @Ui (() -> Unit)? = null,
    explicit: @Ui("label") ((Int) -> Unit)? = null,
    projected: List<@Ui (() -> Unit)?> = emptyList(),
    nonNullable: @Ui (() -> Unit) = {},
    nonNullableParameterized: @Ui ((Int) -> Unit),
    nonNullableProjected: List<@Ui (() -> Unit)> = emptyList(),
    named: @Ui (value: String) -> Unit,
    spacedArguments: @Ui ("label") (() -> Unit),
    commented: @Ui /* type */ (() -> Unit),
    receiver: @Ui (() -> Unit).() -> Unit,
) {}
