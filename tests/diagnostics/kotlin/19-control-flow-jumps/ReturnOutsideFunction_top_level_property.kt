//! verdict: kotlinc 2.4.20 reject h=5b74329269d94d50 RETURN_NOT_ALLOWED@5:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

val top: Int = return 1 //~ K19003 top-level-property
