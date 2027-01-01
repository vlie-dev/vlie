// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cross-tool build and JDK discovery contracts.

#[cfg(unix)]
mod jdk_sync;
#[cfg(unix)]
mod nested;
