// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use adblock::{Engine, request::Request};

#[test]
fn bundled_privacy_filters_target_third_party_requests() {
    let list = prepare_list(PRIVACY_RULES).unwrap();
    assert_eq!(list.rules, PRIVACY_RULES);
    let engine = Engine::new_with_list_text(list.rules);
    for (host, path, kind, third_party, blocked) in [
        ("api.fpjs.io", "identify", "xmlhttprequest", true, true),
        ("fpjscdn.net", "v3/key", "script", true, true),
        (
            "cdn.jsdelivr.net",
            "npm/@fingerprintjs/fingerprintjs@4",
            "script",
            true,
            true,
        ),
        ("cdn.jsdelivr.net", "npm/vue", "script", true, false),
        (
            "unpkg.com",
            "@thumbmarkjs/thumbmarkjs@1",
            "script",
            true,
            true,
        ),
        (
            "esm.sh",
            "@fingerprintjs/fingerprintjs-pro@3",
            "script",
            true,
            true,
        ),
        (
            "cdn.jsdelivr.net",
            "npm/clientjs/dist/client.min.js",
            "script",
            true,
            true,
        ),
        ("unpkg.com", "fingerprintjs2@2", "script", true, true),
        ("unpkg.com", "clientjs@1", "xmlhttprequest", true, false),
        ("unpkg.com", "clientjs@1", "script", false, false),
        (
            "unpkg.com",
            "@fingerprintjs/fingerprintjs-extra",
            "script",
            true,
            false,
        ),
        ("esm.sh.example", "clientjs", "script", true, false),
        (
            "cdn.jsdelivr.net",
            "npm/get-browser-fingerprint-tools/+esm",
            "script",
            true,
            false,
        ),
        (
            "unpkg.com",
            "@thumbmarkjs/thumbmarkjs/package.json",
            "xmlhttprequest",
            true,
            false,
        ),
        ("api.thumbmarkjs.com", "login", "xhr", true, false),
        ("fptls.com.example", "", "xhr", true, false),
        ("www.facebook.com", "tr/?id=1", "image", true, true),
        ("www.google-analytics.com", "g/collect", "ping", true, true),
        ("static.hotjar.com", "record.js", "script", false, false),
        ("hotjar.com.example", "record.js", "script", true, false),
    ] {
        let source = if third_party { "news.example" } else { host };
        let request = Request::new_preparsed(
            &format!("https://{host}/{path}"),
            host,
            source,
            kind,
            third_party,
            "GET",
        );
        assert_eq!(
            engine.check_network_request(&request).should_block(),
            blocked,
            "{host}/{path}"
        );
    }
}

#[test]
fn standard_keeps_card_verification_requests_out_of_tracker_blocks() {
    let trackers = "||m.stripe.com^$third-party,domain=~stripe.network\n\
                    ||r.stripe.com^$ping,script,xmlhttprequest\n\
                    ||c.paypal.com^$image,script\n\
                    ||c6.paypal.com^$image\n\
                    ||paypal.com/v1/r/d/b/$image\n";
    let standard = Engine::new_with_list_text(format!("{PRIVACY_RULES}{trackers}"));
    let aggressive = Engine::new_with_list_text(format!("{AGGRESSIVE_PRIVACY_RULES}{trackers}"));
    let device = "https://m.stripe.com/6";
    let batch = "https://r.stripe.com/b";
    let fraudnet = "https://c.paypal.com/v1/r/d/b/w?f=session&s=shop";
    let fraudnet_v6 = "https://c6.paypal.com/v1/r/d/b/p3?f=session&s=shop";
    let shop = "https://shop.example/";
    let elements = "https://js.stripe.com/";
    for (url, source, kind, method) in [
        (device, shop, "xmlhttprequest", "POST"),
        (batch, elements, "xmlhttprequest", "POST"),
        (batch, "https://checkout.stripe.com/", "ping", "POST"),
        (fraudnet, shop, "image", "GET"),
        (fraudnet_v6, shop, "image", "GET"),
    ] {
        let request = Request::new(url, source, kind, method).unwrap();
        assert!(
            aggressive.check_network_request(&request).should_block(),
            "{url}"
        );
        assert!(
            !standard.check_network_request(&request).should_block(),
            "{url}"
        );
    }
    for (url, source, kind, method) in [
        (device, shop, "xhr", "GET"),
        ("http://m.stripe.com/6", shop, "xhr", "POST"),
        ("https://m.stripe.com/60", shop, "xhr", "POST"),
        (batch, shop, "xhr", "POST"),
        (batch, "https://js.stripe.com.example/", "ping", "POST"),
        ("https://r.stripe.com/0", elements, "xhr", "POST"),
        (fraudnet, shop, "script", "GET"),
        (
            "https://c6.paypal.com/v1/r/d/b/p3?f=session",
            shop,
            "image",
            "GET",
        ),
        (
            "https://www.google-analytics.com/g/collect",
            elements,
            "ping",
            "POST",
        ),
        ("https://api.fpjs.io/identify", elements, "xhr", "POST"),
    ] {
        let request = Request::new(url, source, kind, method).unwrap();
        assert!(
            standard.check_network_request(&request).should_block(),
            "{url} from {source}"
        );
    }
}

#[test]
fn fingerprint_rules_respect_first_party_requests_and_site_scoped_exceptions() {
    let api = "api.thumbmarkjs.com/thumbmark";
    let rules = format!("{PRIVACY_RULES}@@||{api}^$xhr,domain=shop.example");
    let engine = Engine::new_with_list_text(prepare_list(&rules).unwrap().rules);
    for (target, kind, method) in [
        ("fptls.com/", "xmlhttprequest", "GET"),
        (
            "cdn.jsdelivr.net/npm/@thumbmarkjs/thumbmarkjs/dist/thumbmark.umd.js",
            "script",
            "GET",
        ),
        (
            "unpkg.com/@thumbmarkjs/thumbmarkjs@1.14.0/dist/thumbmark.esm.js",
            "script",
            "GET",
        ),
        (
            "cdn.jsdelivr.net/npm/get-browser-fingerprint@latest/+esm",
            "script",
            "GET",
        ),
        (
            "unpkg.com/get-browser-fingerprint/src/index.js",
            "script",
            "GET",
        ),
        (api, "xmlhttprequest", "POST"),
        ("api.thumbmarkjs.com/log", "ping", "POST"),
        ("experimental.thumbmarkjs.com/", "xmlhttprequest", "GET"),
        ("collect.thumbmarkjs.com/beacon", "ping", "POST"),
    ] {
        let (host, _) = target.split_once('/').unwrap();
        let url = format!("https://{target}");
        let blocked = |source, third_party| {
            let request = Request::new_preparsed(&url, host, source, kind, third_party, method);
            engine.check_network_request(&request).should_block()
        };
        assert!(blocked("news.example", true), "{target}");
        assert!(!blocked(host, false), "{target}");
        assert_eq!(blocked("shop.example", true), target != api, "{target}");
    }
}

#[test]
fn manual_rules_and_lists_use_the_same_capability_checks() {
    let supported = [
        "||ads.example^$script,3p,domain=news.example|~shop.news.example",
        "@@||static.example/script.js$script",
        "||ads.example^$badfilter",
        "||ads.example^$xhr,method=POST|~GET",
        "/ad[s0-9]+/$image,match-case",
        "||tracker.example^$removeparam=utm_campaign",
        "||news.example^$csp=script-src 'none'",
        "@@||news.example^$csp",
        "@@||news.example^$generichide",
        "||foo.example^$script,redirect=noop.js",
        "||foo.example^$rewrite=abp-resource:blank-js",
        "||foo.example^$image,redirect-rule=1x1-transparent.gif:5",
        "##.sponsor, #banner",
        r#"site.example,~sub.site.example##div:has(> a[href^="https://ads.example/"])"#,
        "site.*#@#.sponsor",
        "site.example##.sponsor:style(visibility: hidden !important; margin: 0;)",
    ];
    let lines = supported.join("\n");
    validate_rules(&lines).unwrap();
    assert_eq!(prepare_list(&lines).unwrap().rules, format!("{lines}\n"));

    for rule in [
        "||ads.example^$unknown",
        "||ads.example^$to=site.example",
        "||ads.example^$tag=experimental",
        "||ads.example^$script=yes",
        "||ads.example^$domain=site.example|~/regex/",
        "||ads.example^$method=GET|PUT",
        "||ads.example^$method=GET|~GET",
        "||ads.example^$redirect=https://example.com",
        "||ads.example^$redirect-rule=unregistered.js",
        "||ads.example^$rewrite=data:text/javascript,alert(1)",
        "||ads.example^$removeparam=/^utm_/",
        "||ads.example^$csp",
        "||ads.example^$csp=script-src 'none'; report-uri https://example.net",
        "0.0.0.0 ads.example",
        "* * 3p block",
        "example.com##+js(set, foo, true)",
        "example.com#@#+js(noop)",
        "example.com## +js(noop)",
        "example.com#%#//scriptlet('foo')",
        "[$path=/search]example.com#%#//scriptlet('foo')",
        "example.com##^script:has-text(hello)",
        "example.com##.ad:remove()",
        "example.com##.ad:remove-attr(id)",
        "example.com##.ad:remove-class(foo)",
        "example.com##div:has(span:has-text(Sponsored))",
        "example.com#?#div:-abp-contains(Sponsored)",
        "example.com##div:matches-css(color: green)",
        "example.com##div:style(background: url(https://example.com))",
        "example.com##.ad } @import 'https://example.com'; div {",
        "example.com##div[style",
        "example.com,~/site/##.ad",
        "!#include filters.txt",
    ] {
        let input = format!("! first\n||ok.example^\n {rule} \n");
        let error = validate_rules(&input).expect_err(rule);
        assert!(error.starts_with("Line 3:"), "{rule}: {error}");
        let prepared = prepare_list(&input).unwrap();
        assert_eq!(prepared.rules, "||ok.example^\n", "{rule}");
        assert_eq!(prepared.skipped, 1, "{rule}");
    }
}

#[test]
fn short_bare_rules_cannot_block_youtubes_bootstrap_script() {
    let script = Request::new_preparsed(
        "https://www.youtube.com/s/desktop/10f48ce7/jsbin/webcomponents-sd.vflset/webcomponents-sd.js",
        "www.youtube.com",
        "www.youtube.com",
        "script",
        false,
        "GET",
    );
    let saved = "||ads.example^\n! draft\n sd \r\n||youtube.com/youtubei/v1/log_event";
    let prepared = prepare_rules(saved).unwrap();
    let engine = Engine::new_with_list_text(prepared.rules);
    assert!(!engine.check_network_request(&script).should_block());
    assert_eq!(prepared.skipped, 1);
    assert!(validate_rules(saved).unwrap_err().starts_with("Line 3:"));
    assert!(
        engine
            .check_network_request(&Request::new_preparsed(
                "https://www.youtube.com/youtubei/v1/log_event?alt=json",
                "www.youtube.com",
                "www.youtube.com",
                "xhr",
                false,
                "POST",
            ))
            .should_block()
    );
}

#[test]
fn short_tokens_need_explicit_filter_syntax() {
    for token in ["x", "SD", "42"] {
        assert!(validate_rules(token).is_err(), "{token}");
        assert_eq!(prepare_rules(token).unwrap().rules, "");
    }
    let rules = "ads\n/sd/\nsd$script,domain=example.org\n||sd.example^\n##sd\n";
    validate_rules(rules).unwrap();
    assert_eq!(prepare_rules(rules).unwrap().rules, rules);
}

#[test]
fn comments_headers_and_bom_do_not_reach_the_matcher() {
    assert_eq!(prepare_rules("advertising").unwrap().rules, "advertising\n");
    let comments = "\u{feff}[Adblock Plus 2.0]\r\n! Title: fixture\n # note\n#\tmore\n\n";
    validate_rules(comments).unwrap();
    assert!(prepare_list(comments).is_err());
    let list = format!("{comments}  ||ads.example^\r\n  ##.ad  ");
    let prepared = prepare_list(&list).unwrap();
    assert_eq!(prepared.rules, "||ads.example^\n##.ad\n");
    assert_eq!(prepared.skipped, 0);
}

#[test]
fn unsupported_conditions_and_continuations_never_become_unconditional() {
    let input = "!#if env_chromium\n||a.example^\n!#if foo\n||b.example^\n!#endif\n\
                 !#else\n||c.example^\n!#endif\n||d.example^ \\\n||e.example^\n||f.example^";
    let prepared = prepare_list(input).unwrap();
    assert_eq!(prepared.rules, "||f.example^\n");
    assert_eq!(prepared.skipped, 10);
    assert!(validate_rules(input).unwrap_err().starts_with("Line 1:"));
}

#[test]
fn bad_downloads_are_not_replacements() {
    for input in [
        "",
        "Bad Gateway",
        "Forbidden",
        "404",
        "! comment\0\n||good.example^",
        "[\"not a list\"]",
        "<!DOCTYPE html>\n<html>\nerror\n</html>",
        "{\"error\": \"not found\"}",
        "||good.example^\n\0binary",
        "||good.example^\n!#if false\n||bad.example^",
        "!#endif\n||bad.example^",
        "||ad.example^$not-an-option",
    ] {
        assert!(prepare_list(input).is_err(), "{input:?}");
    }
}

#[test]
fn document_rules_block_visits_without_blocking_embeds() {
    let list =
        prepare_list("||blocked.example^$document\n@@||blocked.example/help$document").unwrap();
    let engine = Engine::new_with_list_text(list.rules);
    for (path, kind, blocked) in [
        ("home", "document", true),
        ("help", "document", false),
        ("home", "subdocument", false),
        ("home", "image", false),
    ] {
        let request = Request::new_preparsed(
            &format!("https://blocked.example/{path}"),
            "blocked.example",
            "blocked.example",
            kind,
            false,
            "GET",
        );
        assert_eq!(
            engine.check_network_request(&request).should_block(),
            blocked
        );
    }
}

#[test]
fn prepared_rules_have_the_expected_network_effect() {
    let list = prepare_list(
        "||ads.example^$script,3p\n@@||ads.example/allowed.js$script\n\
         ||news.example^$removeparam=utm_source\n||news.example^$csp=script-src 'none'\n\
         ||other.example^$redirect=unregistered.js",
    )
    .unwrap();
    let engine = Engine::new_with_list_text(list.rules);
    let request = |host, path, kind| {
        Request::new_preparsed(
            &format!("https://{host}/{path}"),
            host,
            "news.example",
            kind,
            host != "news.example",
            "GET",
        )
    };
    for (host, path, kind, blocked) in [
        ("ads.example", "tracker.js", "script", true),
        ("ads.example", "tracker.js", "image", false),
        ("ads.example", "allowed.js", "script", false),
        ("other.example", "tracker.js", "script", false),
    ] {
        let result = engine.check_network_request(&request(host, path, kind));
        assert_eq!(result.should_block(), blocked, "{host}/{path} ({kind})");
    }
    let doc = request("news.example", "?utm_source=id&keep=1", "document");
    assert_eq!(
        engine.check_network_request(&doc).rewritten_url.as_deref(),
        Some("https://news.example/?keep=1")
    );
    assert_eq!(
        engine.get_csp_directives(&doc).as_deref(),
        Some("script-src 'none'")
    );
}

#[test]
fn line_continuation_resets_across_blank_lines_comments_and_directives() {
    let list = prepare_rules(
        "!#if env_chromium\n||a.example^\\\n!#endif\n||b.example^\n||c.example^\\\n\n||d.example^\n||e.example^\\\n! comment\n||f.example^\n",
    )
    .unwrap();
    assert_eq!(list.rules, "||b.example^\n||d.example^\n||f.example^\n");
}

#[test]
fn regex_dollar_anchors_do_not_bypass_network_option_checks() {
    for bad in [
        "||example.com^$tag=foo,removeparam=/^ref$/",
        "||example.com^$method=delete,removeparam=/^ref$/",
        "||example.com^$removeparam=/^ref$/,tag=foo",
    ] {
        assert!(validate_rules(bad).is_err(), "{bad}");
        let prepared = prepare_rules(bad).unwrap();
        assert!(prepared.rules.is_empty(), "{bad}");
        assert_eq!(prepared.skipped, 1, "{bad}");
    }
}
