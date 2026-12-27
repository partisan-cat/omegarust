// SPDX-License-Identifier: GPL-3.0-or-later
//! What the audit of module 5 found (2026-12-26), in `omegaq-net`.
#![allow(clippy::unwrap_used)]

use omegaq_net::LanguageTool;

/// Finding 3. A server of one's own whose name has "languagetool.org" in it, such as
/// `languagetool.organisation.lan`, was taken for the public one and refused.
#[test]
fn an_own_server_with_languagetool_org_in_its_name() {
    // a name that never exists: nobody answers, and that is the right complaint
    let refused =
        LanguageTool::connect("http://languagetool.organisation.invalid:8081").unwrap_err();
    assert_ne!(refused.key, "grammar.public");
}
