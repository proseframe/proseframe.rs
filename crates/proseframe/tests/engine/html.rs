use crate::harness;
use harness::notation::malformed;
use harness::*;

use crate::engine::common::cpu_time::cpu_timed;
use proseframe::engine::{ClipboardPayload, Command, Editor, from_html};
use proseframe::model::{Schema, builtin};

type Paste = (&'static str, &'static str, &'static str);
type Copy = (&'static str, &'static str);
type WordItem = (u8, &'static str, &'static str);

const EMPTY: &str = r#"doc(p("<a>"))"#;

fn editor_at(start: &str) -> Editor {
    editor_for(&Built::from_notation(start))
}

fn paste_html(start: &str, html: &str) -> Editor {
    let mut ed = editor_at(start);
    ed.execute(Command::Paste(ClipboardPayload {
        text: String::new(),
        fragment: None,
        html: Some(html.to_owned()),
    }))
    .expect("the paste runs");
    assert_eq!(malformed(ed.document()), Vec::<String>::new(), "{html}");
    ed
}

fn copy_of(ed: &mut Editor) -> ClipboardPayload {
    let outcome = ed.execute(Command::Copy).expect("the copy runs");
    outcome.clipboard().expect("a copy").clone()
}

fn copied_html(start: &str) -> String {
    copy_of(&mut editor_at(start)).html.expect("html")
}

fn copied_whole(ed: &mut Editor) -> String {
    ed.execute(Command::SelectAll).expect("select all");
    copy_of(ed).html.expect("html")
}

fn report(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

fn each_pastes_as(cases: &[Paste]) {
    let wrong = cases.iter().filter_map(|(start, html, want)| {
        let ed = paste_html(start, html);
        let got = shown(&ed);
        (got != *want).then(|| format!("{html}\n into {start}\n  got {got}\n want {want}"))
    });
    report(wrong.collect());
}

fn each_copies_back_as(cases: &[(&str, &str)]) {
    let wrong = cases.iter().filter_map(|(html, want)| {
        let got = copied_whole(&mut paste_html(EMPTY, html));
        (got != *want).then(|| format!("{html}\n  got {got}\n want {want}"))
    });
    report(wrong.collect());
}

fn each_copies_as(cases: &[Copy]) {
    let wrong = cases.iter().filter_map(|(start, want)| {
        let got = copied_html(start);
        (got != *want).then(|| format!("{start}\n  got {got}\n want {want}"))
    });
    report(wrong.collect());
}

#[test]
fn a_copy_writes_each_kind_of_block_as_its_own_element() {
    each_copies_as(&[
        (
            r#"doc(p("<a>one"), p("two<b>"))"#,
            r#"<p data-proseframe="">one</p><p>two</p>"#,
        ),
        (
            r#"doc(h1("<a>big"), h3("small<b>"))"#,
            r#"<h1 data-proseframe="">big</h1><h3>small</h3>"#,
        ),
        (
            r#"doc(pre("<a>let a = 1;\nlet b = 2;<b>"))"#,
            "<pre data-proseframe=\"\"><code>let a = 1;\nlet b = 2;</code></pre>",
        ),
        (
            r#"doc(blockquote(p("<a>said"), p("twice<b>")))"#,
            r#"<blockquote data-proseframe=""><p>said</p><p>twice</p></blockquote>"#,
        ),
        (
            r#"doc(p("<a>above"), hr(), p("below<b>"))"#,
            r#"<p data-proseframe="">above</p><hr><p>below</p>"#,
        ),
        (
            r#"doc(ul(li(p("<a>one"), ul(li(p("inner")))), li(p("two<b>"))))"#,
            r#"<ul data-proseframe=""><li>one<ul><li>inner</li></ul></li><li>two</li></ul>"#,
        ),
        (
            r#"doc(ol(li(p("<a>first")), li(p("second"))), ul(li(p("dot<b>"))))"#,
            r#"<ol data-proseframe=""><li>first</li><li>second</li></ol><ul><li>dot</li></ul>"#,
        ),
    ]);
}

#[test]
fn a_copy_writes_formatting_as_tags_and_keeps_them_open_across_shared_runs() {
    each_copies_as(&[
        (
            r#"doc(p("<a>a ", strong("bold"), " ", em("slanted"), " ", u("under"), " ", s("struck"), " ", code("mono<b>")))"#,
            r#"<p data-proseframe="">a <strong>bold</strong> <em>slanted</em> <u>under</u> <s>struck</s> <code>mono</code></p>"#,
        ),
        (
            r#"doc(p("<a>", strong("only bold "), strong(em("both")), em(" only slanted<b>")))"#,
            r#"<p data-proseframe=""><strong>only bold <em>both</em></strong><em> only slanted</em></p>"#,
        ),
        (
            r#"doc(p("<a>see ", a({href: "https://example.com/a?b=1&c=2"}, "the page<b>")))"#,
            r#"<p data-proseframe="">see <a href="https://example.com/a?b=1&amp;c=2">the page</a></p>"#,
        ),
        (
            r#"doc(p("<a>one\ntwo<b>"))"#,
            r#"<p data-proseframe="">one<br>two</p>"#,
        ),
    ]);
}

#[test]
fn copied_text_cannot_become_markup() {
    each_copies_as(&[
        (
            r#"doc(p("<a>if a < b && b > c </p></script><b>"))"#,
            r#"<p data-proseframe="">if a &lt; b &amp;&amp; b &gt; c &lt;/p&gt;&lt;/script&gt;</p>"#,
        ),
        (
            r#"doc(p("<a>", a({href: "https://example.com/\"><b>x"}, "out<b>")))"#,
            r#"<p data-proseframe=""><a href="https://example.com/&quot;&gt;&lt;b&gt;x">out</a></p>"#,
        ),
        (
            r#"doc(p("<a>", a({href: "javascript:alert(1)"}, "click<b>")))"#,
            r#"<p data-proseframe=""><a href="">click</a></p>"#,
        ),
    ]);
}

#[test]
fn a_copy_pasted_back_as_html_is_the_same_document() {
    let docs = [
        r#"doc(p("plain"), h2("heading"), p("after"))"#,
        r#"doc(p("a ", strong("bold "), strong(em("both")), em(" slanted"), " ", code("mono"), " ", u("under"), " ", s("struck")))"#,
        r#"doc(p("see ", a({href: "https://example.com/a?b=1&c=2"}, "the page"), " now"))"#,
        r#"doc(ul(li(p("one"), ol(li(p("inner")), li(p("deeper")))), li(p("two"))), p("end"))"#,
        r#"doc(blockquote(p("said"), ul(li(p("point")))), p("end"))"#,
        r#"doc(pre("fn main() {\n    body();\n}"), p("end"))"#,
        r#"doc(p("above"), hr, p("a < b & c > d \"quoted\""))"#,
        r#"doc(p("one\ntwo"), h1(), p("* not a bullet, _not slanted_"))"#,
        r#"doc(p("before"), p(), h2(), blockquote(p()), ul(li(p())), p("after"))"#,
        "doc(p(\"an en\u{2013}dash, an em\u{2014}dash, \u{2018}quotes\u{2019} and \u{2026}\"))",
    ];
    let wrong = docs.iter().filter_map(|doc| {
        let html = copied_whole(&mut editor_at(doc));
        let back = paste_html(EMPTY, &html);
        let got = render(back.document(), None);
        (got != *doc).then(|| format!("{doc}\n through {html}\n  got {got}"))
    });
    report(wrong.collect());
}

#[test]
fn pasted_blocks_arrive_as_headings_paragraphs_quotes_code_and_rules() {
    each_pastes_as(&[
        (
            EMPTY,
            "<h1>Title</h1><p>Body</p><h4>Minor</h4>",
            r#"doc(h1("Title"), p("Body"), h4("Minor<a>"))"#,
        ),
        (
            EMPTY,
            "<blockquote><p>said</p><p>twice</p></blockquote><p>end</p>",
            r#"doc(blockquote(p("said"), p("twice")), p("end<a>"))"#,
        ),
        (
            EMPTY,
            "<pre><code>let a = 1;\n  let b = 2;</code></pre><p>end</p>",
            r#"doc(pre("let a = 1;\n  let b = 2;"), p("end<a>"))"#,
        ),
        (
            EMPTY,
            "<p>above</p><hr><p>below</p>",
            r#"doc(p("above"), hr, p("below<a>"))"#,
        ),
        (
            EMPTY,
            "<div>one</div><section><div>two</div></section><article>three</article>",
            r#"doc(p("one"), p("two"), p("three<a>"))"#,
        ),
        (
            EMPTY,
            "<html><body><p>one</p><p>two</p></body></html>",
            r#"doc(p("one"), p("two<a>"))"#,
        ),
        (
            EMPTY,
            "<div>before<hr>after</div><div>loose<p>tight</p></div>",
            r#"doc(p("before"), hr, p("after"), p("loose"), p("tight<a>"))"#,
        ),
        (
            EMPTY,
            "<blockquote>bare</blockquote><p>between</p><blockquote><h3>title</h3></blockquote>",
            r#"doc(blockquote(p("bare")), p("between"), blockquote(h3("title<a>")))"#,
        ),
        (
            EMPTY,
            "<header>a</header><main><aside>b</aside><address>c</address></main>\
             <figure>d<figcaption>e</figcaption></figure><dl><dt>f</dt><dd>g</dd></dl>\
             <form><fieldset>h</fieldset></form><footer>i</footer><center>j</center>",
            r#"doc(p("a"), p("b"), p("c"), p("d"), p("e"), p("f"), p("g"), p("h"), p("i"), p("j<a>"))"#,
        ),
        (
            EMPTY,
            "just some text\nwith a newline",
            r#"doc(p("just some text with a newline<a>"))"#,
        ),
        (
            EMPTY,
            "<p>a<img src='p.gif' width='1' height='1'><img src='p.gif' width='2' height='2'>\
             <img src='p.gif' role='presentation'>b</p>",
            r#"doc(p("ab<a>"))"#,
        ),
    ]);
}

#[test]
fn pasted_formatting_comes_from_tags_and_from_inline_styles() {
    each_pastes_as(&[
        (
            EMPTY,
            "<p><b>b</b> <strong>strong</strong> <i>i</i> <em>em</em> <u>u</u> <s>s</s> <del>del</del> <code>code</code></p>",
            r#"doc(p(strong("b"), " ", strong("strong"), " ", em("i"), " ", em("em"), " ", u("u"), " ", s("s"), " ", s("del"), " ", code("code<a>")))"#,
        ),
        (
            EMPTY,
            r#"<p><span style="font-weight:700">heavy</span> <span style="font-weight: bold">bold</span> <span style="font-style:italic">slanted</span> <span style="text-decoration:underline">under</span> <span style="text-decoration: line-through">struck</span></p>"#,
            r#"doc(p(strong("heavy"), " ", strong("bold"), " ", em("slanted"), " ", u("under"), " ", s("struck<a>")))"#,
        ),
        (
            EMPTY,
            r#"<b style="font-weight:normal" id="docs-internal-guid-1"><p><span style="font-weight:400">plain </span><span style="font-weight:700">heavy</span></p></b>"#,
            r#"doc(p("plain ", strong("heavy<a>")))"#,
        ),
        (
            EMPTY,
            r#"<p><i>slanted <span style="font-style:normal">upright</span></i> <u>under <span style="text-decoration:none">bare</span></u></p>"#,
            r#"doc(p(em("slanted "), "upright ", u("under "), "bare<a>"))"#,
        ),
        (
            EMPTY,
            "<p><b>bold <i>both</b> slanted</i> plain</p>",
            r#"doc(p(strong("bold "), strong(em("both")), " slanted plain<a>"))"#,
        ),
        (
            EMPTY,
            "<p><ins>ins</ins> <strike>strike</strike> <tt>tt</tt> <kbd>kbd</kbd> <samp>samp</samp> \
             <sup>sup</sup> <sub>sub</sub> <sub><sup>both</sup></sub></p>",
            r#"doc(p(u("ins"), " ", s("strike"), " ", code("tt"), " ", code("kbd"), " ", code("samp"), " ", superscript("sup"), " ", subscript("sub"), " ", superscript("both<a>")))"#,
        ),
        (
            EMPTY,
            "<p><span>span</span> <font>font</font> <mark>mark</mark> <small>small</small> <big>big</big> \
             <abbr>abbr</abbr> <cite>cite</cite> <label>label</label> <a>bare</a> <a href=''>empty</a></p>",
            r#"doc(p("span font mark small big abbr cite label bare empty<a>"))"#,
        ),
        (
            EMPTY,
            r#"<p><span style="font-weight: BOLDER">bolder</span> <span style="font-weight:600">six</span> <span style="font-weight:900">nine</span> <span style="font-weight:400">four</span> <span style="font-style : italic">spaced</span> <span style="font-style:oblique">oblique</span> <span style="text-decoration-line: line-through">line</span></p>"#,
            r#"doc(p(strong("bolder"), " ", strong("six"), " ", strong("nine"), " four ", em("spaced"), " ", em("oblique"), " ", s("line<a>")))"#,
        ),
        (
            EMPTY,
            r#"<p><span style="font-family:Menlo, monospace">a</span> <span style="font-family:&quot;Courier New&quot;">b</span> <span style="font-family:Consolas">c</span> <span style="font-family:'Roboto Mono'">d</span> <span style="font-family:&quot;Source Code Pro&quot;">e</span> <span style="font-family:Monaco">f</span> <span style="font-family:Arial, sans-serif">g</span> <span style="color:#ff0000;font-size:14pt">h</span></p>"#,
            r#"doc(p(code("a"), " ", code("b"), " ", code("c"), " ", code("d"), " ", code("e"), " ", code("f"), " g h<a>"))"#,
        ),
        (
            EMPTY,
            r#"<p><span style="vertical-align:super">up</span> <span style="vertical-align: sub">down</span> <span style="vertical-align:middle">mid</span> <span style="font-variant:small-caps">caps</span> <span style="font-variant-caps: small-caps">more</span> <span style="font-variant:all-small-caps">all</span></p>"#,
            r#"doc(p(superscript("up"), " ", subscript("down"), " mid ", small-caps("caps"), " ", small-caps("more"), " all<a>"))"#,
        ),
        (
            EMPTY,
            "<p><b><span style='font-weight:400'>a</span></b> <s><span style='text-decoration:none'>b</span></s> \
             <sup><span style='vertical-align:baseline'>c</span></sup> \
             <span style='font-variant:small-caps'><span style='font-variant:normal'>d</span></span> \
             <b><span style='font-weight:700'>e</span></b></p>",
            r#"doc(p("a b c d ", strong("e<a>")))"#,
        ),
        (
            EMPTY,
            "<P CLASS=Big STYLE='font-weight:bold' data-empty ALT=\"quoted\" title=unquoted>x</P>",
            r#"doc(p(strong("x<a>")))"#,
        ),
        (
            EMPTY,
            "<p><b>one</b><b> two</b><span>three</span> four</p>",
            r#"doc(p(strong("one two"), "three four<a>"))"#,
        ),
    ]);
}

#[test]
fn pasted_lists_keep_their_kind_and_nesting_and_a_word_list_loses_its_typed_markers() {
    each_pastes_as(&[
        (
            EMPTY,
            "<ul><li>one</li><li>two</li></ul>",
            r#"doc(ul(li(p("one")), li(p("two<a>"))))"#,
        ),
        (
            EMPTY,
            "<ol><li>first</li><li>second<ul><li>inner</li></ul></li><li>third</li></ol>",
            r#"doc(ol(li(p("first")), li(p("second"), ul(li(p("inner")))), li(p("third<a>"))))"#,
        ),
        (
            EMPTY,
            "<ul><li><p>wrapped</p></li><li><p>item</p><p>more</p></li></ul>",
            r#"doc(ul(li(p("wrapped")), li(p("item"), p("more<a>"))))"#,
        ),
        (
            EMPTY,
            "<ul><li><ul><li>only inner</li></ul></li></ul>",
            r#"doc(ul(li(p("only inner<a>"))))"#,
        ),
        (
            EMPTY,
            "<p>before</p><ul><li>one</li></ul><p>after</p>",
            r#"doc(p("before"), ul(li(p("one"))), p("after<a>"))"#,
        ),
        (
            EMPTY,
            "<p class=MsoListParagraph style='mso-list:l0 level1 lfo1'><!--[if !supportLists]-->·<!--[endif]-->one</p>\
             <p class=MsoListParagraph style='mso-list:l0 level2 lfo1'><!--[if !supportLists]-->o<!--[endif]-->inner</p>\
             <p class=MsoListParagraph style='mso-list:l0 level1 lfo1'><!--[if !supportLists]-->·<!--[endif]-->two</p>",
            r#"doc(ul(li(p("one"), ul(li(p("inner")))), li(p("two<a>"))))"#,
        ),
        (
            EMPTY,
            "<p class=MsoListParagraph style='mso-list:l1 level1 lfo2'><!--[if !supportLists]-->1.<!--[endif]-->first</p>\
             <p class=MsoListParagraph style='mso-list:l1 level1 lfo2'><!--[if !supportLists]-->2.<!--[endif]-->second</p>",
            r#"doc(ol(li(p("first")), li(p("second<a>"))))"#,
        ),
        (
            EMPTY,
            "<menu><li>one</li><li>two</li></menu>",
            r#"doc(ul(li(p("one")), li(p("two<a>"))))"#,
        ),
        (
            EMPTY,
            "<dir><li>one</li><li>two</li></dir>",
            r#"doc(ul(li(p("one")), li(p("two<a>"))))"#,
        ),
        (EMPTY, "<li>lonely</li>", r#"doc(ul(li(p("lonely<a>"))))"#),
        (
            EMPTY,
            "<table><tr><td>one<li>dot</li></td><td>two</td></tr></table>",
            r#"doc(table(tr(td(p("one"), ul(li(p("dot")))), td(p("two<a>")))), p())"#,
        ),
        (
            EMPTY,
            "<blockquote>one<li>dot</li></blockquote>",
            r#"doc(blockquote(p("one"), ul(li(p("dot<a>")))))"#,
        ),
        (
            EMPTY,
            "<ul><li>a<ol><li>b<ul><li>c</li></ul></li></ol></li><li>d</li></ul><ol><li>e</li></ol>",
            r#"doc(ul(li(p("a"), ol(li(p("b"), ul(li(p("c")))))), li(p("d"))), ol(li(p("e<a>"))))"#,
        ),
        (
            EMPTY,
            "<ul><li>one<p>para</p></li><li><div>two</div><div>para</div></li></ul>",
            r#"doc(ul(li(p("one"), p("para")), li(p("two"), p("para<a>"))))"#,
        ),
        (
            EMPTY,
            "<ul><li>one<ul><li>sub</li></ul>more</li></ul>",
            r#"doc(ul(li(p("one"), ul(li(p("sub"))), p("more<a>"))))"#,
        ),
    ]);
}

#[test]
fn a_pasted_link_keeps_a_safe_address_and_loses_an_unsafe_one() {
    each_pastes_as(&[
        (
            EMPTY,
            r#"<p>see <a href="https://example.com/a?b=1&amp;c=2">the page</a></p>"#,
            r#"doc(p("see ", a({href: "https://example.com/a?b=1&c=2"}, "the page<a>")))"#,
        ),
        (
            EMPTY,
            r#"<p><a href="mailto:ada@example.com">write</a> <a href="/relative/path">here</a></p>"#,
            r#"doc(p(a({href: "mailto:ada@example.com"}, "write"), " ", a({href: "/relative/path"}, "here<a>")))"#,
        ),
        (
            EMPTY,
            r#"<p><a href="javascript:alert(1)">click</a> <a href=" JaVa&#10;Script:alert(1)">again</a> <a href="data:text/html,x">data</a></p>"#,
            r#"doc(p("click again data<a>"))"#,
        ),
        (
            EMPTY,
            r#"<p><a href="https://example.com"><b>bold</b> link</a></p>"#,
            r#"doc(p(strong(a({href: "https://example.com"}, "bold")), a({href: "https://example.com"}, " link<a>")))"#,
        ),
        (
            EMPTY,
            r##"<p><a href="#top">top</a> <a href="?q=1">query</a></p>"##,
            r##"doc(p(a({href: "#top"}, "top"), " ", a({href: "?q=1"}, "query<a>")))"##,
        ),
        (
            EMPTY,
            r#"<p><a href="vbscript:msgbox(1)">one</a> <a href="file:///etc/passwd">two</a> <a href="unknown-protocol://x">three</a> <a href="java&#9;script:alert(1)">four</a> <a href="&#1;javascript:alert(1)">five</a></p>"#,
            r#"doc(p("one two three four five<a>"))"#,
        ),
        (
            EMPTY,
            r#"<p><span data-mark-key="link" data-mark-attr="href" data-mark-value="javascript:alert(1)">click</span></p>"#,
            r#"doc(p("click<a>"))"#,
        ),
    ]);
}

#[test]
fn scripts_styles_comments_and_unknown_elements_never_reach_the_document() {
    each_pastes_as(&[
        (
            EMPTY,
            "<!DOCTYPE html><html><head><title>Tab name</title><style>p { color: red }</style>\
             <script>alert('x')</script></head><body><!-- note --><p>kept</p></body></html>",
            r#"doc(p("kept<a>"))"#,
        ),
        (
            EMPTY,
            "<p>one<script>steal()</script> two<style>.a{}</style><!-- gone --> three</p>",
            r#"doc(p("one two three<a>"))"#,
        ),
        (
            EMPTY,
            "<!--[if gte mso 9]><xml><o:OfficeDocumentSettings>settings</o:OfficeDocumentSettings></xml><![endif]-->\
             <p class=MsoNormal>word<o:p></o:p></p>",
            r#"doc(p("word<a>"))"#,
        ),
        (
            EMPTY,
            r#"<p onclick="steal()" style="color:red;position:fixed" class="x">quiet <font color="red">red</font> <custom-tag>custom</custom-tag></p>"#,
            r#"doc(p("quiet red custom<a>"))"#,
        ),
        (
            EMPTY,
            r#"<p>a<iframe src="https://example.com"></iframe><object data="x"></object><input value="typed"><button>press</button>b</p>"#,
            r#"doc(p("apressb<a>"))"#,
        ),
        (
            EMPTY,
            "<p>a</p><!--><p>b</p><!---><?xml version=\"1.0\"?><p>c</p><!-- real -->",
            r#"doc(p("a"), p("b"), p("c<a>"))"#,
        ),
        (
            EMPTY,
            "<style>p { content: \"<p>ghost</p>\"; }</style>\
             <script>if (a < b) { alert('<p>no</p>') }</script><p>only this</p>",
            r#"doc(p("only this<a>"))"#,
        ),
    ]);
}

#[test]
fn pasted_whitespace_collapses_outside_code_and_entities_become_their_characters() {
    each_pastes_as(&[
        (
            EMPTY,
            "<div>\n  <p>\n    one\n    two\t three   four\n  </p>\n  <p>five</p>\n</div>\n",
            r#"doc(p("one two three four"), p("five<a>"))"#,
        ),
        (
            EMPTY,
            "<p>&nbsp;one&nbsp;&nbsp;two \u{a0} three&#160;four&nbsp;</p><p>&nbsp;</p><p>five</p>",
            r#"doc(p("one two three four"), p(), p("five<a>"))"#,
        ),
        (
            EMPTY,
            "<p>a &lt;b&gt; &amp; &quot;c&quot; &#233; &#x1F600; &copy; &bogus;</p>",
            "doc(p(\"a <b> & \\\"c\\\" é 😀 © &bogus;<a>\"))",
        ),
        (
            EMPTY,
            "<pre>\n  two  spaces\r\n\tand a tab   \n</pre><p>end</p>",
            "doc(pre(\"  two  spaces\\n\tand a tab\"), p(\"end<a>\"))",
        ),
        (
            EMPTY,
            "<p>one<br>two<br></p><p>three</p>",
            r#"doc(p("one\ntwo"), p("three<a>"))"#,
        ),
        (
            EMPTY,
            "<p>&ndash;&mdash;&hellip;&lsquo;&rsquo;&ldquo;&rdquo;&bull;&copy;&reg;&trade;&middot;&apos; 5 &notareference; 6 &amp 7</p>",
            "doc(p(\"\u{2013}\u{2014}\u{2026}\u{2018}\u{2019}\u{201c}\u{201d}\u{2022}\u{a9}\u{ae}\u{2122}\u{b7}' 5 &notareference; 6 &amp 7<a>\"))",
        ),
        (
            EMPTY,
            "<p>Silben&shy;trennung Silben&#173;trennung Silben&#xAD;trennung</p>",
            "doc(p(\"Silben\u{ad}trennung Silben\u{ad}trennung Silben\u{ad}trennung<a>\"))",
        ),
        (
            EMPTY,
            "<p>&#128;&#130;&#133;&#145;&#147;&#148;&#151;&#153;&#159; b&#146;c&#150;d</p>",
            "doc(p(\"\u{20ac}\u{201a}\u{2026}\u{2018}\u{201c}\u{201d}\u{2014}\u{2122}\u{178} b\u{2019}c\u{2013}d<a>\"))",
        ),
        (
            EMPTY,
            "<p>a&#0;b&#xD800;c&#x110000;d x&#x81;&#x8d;y</p>",
            "doc(p(\"a\u{fffd}b\u{fffd}c\u{fffd}d x\u{81}\u{8d}y<a>\"))",
        ),
        (
            EMPTY,
            "<p>one<br> \n two</p><p>three <br>four</p><p>five<br><br>six</p>",
            r#"doc(p("one\ntwo"), p("three\nfour"), p("five\n\nsix<a>"))"#,
        ),
        (
            EMPTY,
            "<pre>\n  two spaces  in\tit\n\n  and a blank line\n   </pre><pre>a\r\nb\rc</pre><p>end</p>",
            "doc(pre(\"  two spaces  in\tit\\n\\n  and a blank line\"), pre(\"a\\nb\\nc\"), p(\"end<a>\"))",
        ),
        (
            EMPTY,
            "<pre><code>\nkept</code></pre><pre>\ndropped</pre><pre>\n\none kept</pre>\
             <pre>\n<code>\nkept again</code></pre><p>end</p>",
            r#"doc(pre("\nkept"), pre("dropped"), pre("\none kept"), pre("\nkept again"), p("end<a>"))"#,
        ),
        (
            EMPTY,
            "<pre><div><code>\nx</code></div></pre><pre><code>a<code>\nb</code></code></pre><p>end</p>",
            r#"doc(pre(code("\nx")), pre("a", code("\nb")), p("end<a>"))"#,
        ),
    ]);
}

#[test]
fn an_empty_block_is_kept_only_when_it_was_written_on_purpose() {
    each_pastes_as(&[
        (
            EMPTY,
            "<p>one</p><p></p><p>two</p>",
            r#"doc(p("one"), p(), p("two<a>"))"#,
        ),
        (
            EMPTY,
            "<p>one</p><p><br></p><p>two</p>",
            r#"doc(p("one"), p(), p("two<a>"))"#,
        ),
        (
            EMPTY,
            "<p>one</p>\n   <div>   </div>\n<span> </span><p>two</p>",
            r#"doc(p("one"), p("two<a>"))"#,
        ),
        (
            EMPTY,
            "<ul><li>one</li><li></li><li>three</li></ul>",
            r#"doc(ul(li(p("one")), li(p()), li(p("three<a>"))))"#,
        ),
    ]);
}

#[test]
fn a_paste_into_text_joins_the_line_and_replaces_what_was_selected() {
    each_pastes_as(&[
        (
            r#"doc(p("ab<a>cd"))"#,
            "<b>X</b>",
            r#"doc(p("ab", strong("X"), "<a>cd"))"#,
        ),
        (r#"doc(p("a<a>bc<b>d"))"#, "<p>X</p>", r#"doc(p("aX<a>d"))"#),
        (
            r#"doc(p("ab<a>cd"))"#,
            "<p>X</p><p>Y</p>",
            r#"doc(p("abX"), p("Y<a>cd"))"#,
        ),
        (
            r#"doc(h2("ab<a>cd"))"#,
            "<p>X</p>",
            r#"doc(h2("abX<a>cd"))"#,
        ),
        (
            r#"doc(ul(li(p("ab<a>cd"))))"#,
            "<ul><li>X</li><li>Y</li></ul>",
            r#"doc(ul(li(p("abX")), li(p("Y<a>cd"))))"#,
        ),
    ]);
}

#[test]
fn typed_markdown_becomes_formatting_only_when_the_html_is_not_an_editors_own() {
    each_pastes_as(&[
        (
            EMPTY,
            "<p>a **bold** word and https://example.com/page here</p>",
            r#"doc(p("a ", strong("bold"), " word and ", a({href: "https://example.com/page"}, "https://example.com/page"), " here<a>"))"#,
        ),
        (
            EMPTY,
            r#"<p data-proseframe="">a **bold** word and https://example.com/page here</p>"#,
            r#"doc(p("a **bold** word and https://example.com/page here<a>"))"#,
        ),
    ]);
}

#[test]
fn alignment_language_and_tabs_survive_a_paste_and_the_next_copy() {
    let cases: [Copy; 5] = [
        (
            r#"<p style="text-align:center">mid</p>"#,
            r#"<p data-proseframe="" style="text-align:center">mid</p>"#,
        ),
        (
            "<p class=MsoNormal align=right style='text-align:right'>edge</p>",
            r#"<p data-proseframe="" style="text-align:right">edge</p>"#,
        ),
        (
            r#"<div style="text-align: center"><p>inherited</p></div>"#,
            r#"<p data-proseframe="" style="text-align:center">inherited</p>"#,
        ),
        (
            r#"<p>hello</p><div lang="fr"><p>bonjour</p></div><p lang="de">hallo</p>"#,
            r#"<p data-proseframe="">hello</p><p lang="fr">bonjour</p><p lang="de">hallo</p>"#,
        ),
        (
            "<p>a<span style='mso-tab-count:2'>      </span>b</p>",
            "<p data-proseframe=\"\">a<span style=\"white-space:pre;mso-tab-count:1\">\t</span>\
             <span style=\"white-space:pre;mso-tab-count:1\">\t</span>b</p>",
        ),
    ];
    each_copies_back_as(&cases);
}

#[test]
fn text_direction_is_read_from_a_block_or_what_wraps_it_and_survives_the_next_copy() {
    each_copies_back_as(&[
        (
            r#"<p>intro</p><p dir="rtl">one</p><p style="direction: rtl">two</p><p dir=RTL>three</p>"#,
            r#"<p data-proseframe="">intro</p><p dir="rtl">one</p><p dir="rtl">two</p><p dir="rtl">three</p>"#,
        ),
        (
            r#"<p>intro</p><div dir="rtl"><p>one</p><section><p>two</p></section></div><p>after</p>"#,
            r#"<p data-proseframe="">intro</p><p dir="rtl">one</p><p dir="rtl">two</p><p>after</p>"#,
        ),
        (
            r#"<p>intro</p><p><span dir="rtl">one</span> <bdo dir="rtl">two</bdo> <bdi dir="rtl">three</bdi></p>"#,
            r#"<p data-proseframe="">intro</p><p>one two three</p>"#,
        ),
        (
            r#"<p>intro</p><p dir="ltr">plain</p><p dir="ltr">שלום</p><p>שלום</p>"#,
            r#"<p data-proseframe="">intro</p><p>plain</p><p dir="ltr">שלום</p><p dir="rtl" data-attr-dir="auto">שלום</p>"#,
        ),
        (
            r#"<p>intro</p><p dir="rtl" style="text-align:right">start</p><p dir="rtl" style="text-align:left">end</p>"#,
            r#"<p data-proseframe="">intro</p><p dir="rtl">start</p><p dir="rtl" style="text-align:left">end</p>"#,
        ),
        (
            r#"<p>intro</p><ul dir="rtl"><li>one</li></ul><h3 dir="rtl">two</h3><p style="direction: rtl !important">three</p>"#,
            r#"<p data-proseframe="">intro</p><ul><li dir="rtl">one</li></ul><h3 dir="rtl">two</h3><p dir="rtl">three</p>"#,
        ),
        (
            r#"<p>intro</p><pre dir="rtl">one</pre><p dir="sideways">two</p><p dir="auto">שלום</p><p dir="rtl" data-attr-dir="auto">שלום</p>"#,
            r#"<p data-proseframe="">intro</p><pre><code>one</code></pre><p>two</p><p dir="rtl" data-attr-dir="auto">שלום</p><p dir="rtl" data-attr-dir="auto">שלום</p>"#,
        ),
    ]);
}

#[test]
fn broken_and_hostile_html_pastes_without_losing_text() {
    let deep = format!("{}deep{}", "<b>".repeat(5000), "</b>".repeat(5000));
    let ed = paste_html(EMPTY, &deep);
    assert_eq!(
        render(ed.document(), None),
        r#"doc(p(strong("deep")))"#,
        "five thousand nested tags"
    );
    each_pastes_as(&[
        (
            EMPTY,
            "<p>one<p>two</i></span><h2>three",
            r#"doc(p("one"), p("two"), h2("three<a>"))"#,
        ),
        (
            EMPTY,
            "<ul><li>one<li>two</ul>",
            r#"doc(ul(li(p("one")), li(p("two<a>"))))"#,
        ),
        (
            EMPTY,
            "<p>kept</p><!-- never closed <p>lost</p>",
            r#"doc(p("kept<a>"))"#,
        ),
        (
            EMPTY,
            "<p>kept <b attr=\"never closed>lost</b></p>",
            r#"doc(p("kept<a>"))"#,
        ),
        (
            EMPTY,
            "a < b and <3 & more",
            r#"doc(p("a < b and <3 & more<a>"))"#,
        ),
        (r#"doc(p("ab<a>"))"#, "", r#"doc(p("ab<a>"))"#),
        (
            r#"doc(p("ab<a>"))"#,
            "<script>x</script>  ",
            r#"doc(p("ab<a>"))"#,
        ),
        (
            EMPTY,
            "</div>stray close</p></b>",
            r#"doc(p("stray close<a>"))"#,
        ),
        (EMPTY, "<<<>>><>", r#"doc(p("<<<>>><><a>"))"#),
        (
            EMPTY,
            "<p>1 < 2 and 3 > 2</p>",
            r#"doc(p("1 < 2 and 3 > 2<a>"))"#,
        ),
        (
            EMPTY,
            "<p>kept</p><style>body{} <p>lost</p>",
            r#"doc(p("kept<a>"))"#,
        ),
        (EMPTY, "<p>kept</p><span style='x", r#"doc(p("kept<a>"))"#),
        (
            EMPTY,
            "<p>a<!--[if !supportLists]-->b</p><p>c</p>",
            r#"doc(p("a"), p("c<a>"))"#,
        ),
    ]);
}

#[test]
fn alignment_is_read_from_every_spelling_a_block_can_carry_and_from_nothing_else() {
    each_copies_back_as(&[
        (
            r#"<p align=right>a</p><h2 style="text-align: end">b</h2><p style="text-align:left">c</p><p style="text-align: center !important">d</p><p style="text-align:-webkit-center">e</p>"#,
            r#"<p data-proseframe="" style="text-align:right">a</p><h2 style="text-align:right">b</h2><p>c</p><p style="text-align:center">d</p><p style="text-align:center">e</p>"#,
        ),
        (
            "<p style='text-align:justify;text-justify:inter-ideograph'>a</p>\
             <p style='text-align:justify;text-justify:distribute-all-lines'>b</p>\
             <p style='text-align:justify;text-align-last:justify'>c</p>\
             <p style='text-align:justify-all'>d</p>",
            "<p data-proseframe=\"\" style=\"text-align:justify\">a</p>\
             <p style=\"text-align:justify;text-align-last:justify;text-justify:distribute-all-lines\">b</p>\
             <p style=\"text-align:justify;text-align-last:justify;text-justify:distribute-all-lines\">c</p>\
             <p style=\"text-align:justify;text-align-last:justify;text-justify:distribute-all-lines\">d</p>",
        ),
        (
            "<center>a</center><ul><li style='text-align:center'>b</li></ul>\
             <div style='text-align:center'><p>c</p><p style='text-align:left'>d</p></div>",
            "<p data-proseframe=\"\" style=\"text-align:center\">a</p>\
             <ul><li style=\"text-align:center\">b</li></ul>\
             <p style=\"text-align:center\">c</p><p>d</p>",
        ),
        (
            "<p><span style='text-align:center'>a</span></p><pre style='text-align:center'>b</pre>",
            r#"<p data-proseframe="">a</p><pre><code>b</code></pre>"#,
        ),
        (
            "<p>intro</p><table align=center><tr><td style='text-align:right'>1</td><td>2</td></tr></table>",
            "<p data-proseframe=\"\">intro</p><table><tbody><tr><td><p style=\"text-align:right\">1</p></td>\
             <td><p>2</p></td></tr></tbody></table><p></p>",
        ),
    ]);
}

#[test]
fn left_and_right_in_a_right_to_left_block_are_its_end_and_its_start() {
    each_copies_back_as(&[
        (
            "<p>intro</p><p class=MsoNormal dir=RTL style='text-align:right;direction:rtl'>a</p>\
             <p dir=rtl align=right>b</p><p dir=rtl style='text-align:end'>c</p>\
             <p dir=rtl style='text-align:center'>d</p><div style='text-align:left'><p dir=rtl>e</p></div>",
            "<p data-proseframe=\"\">intro</p><p dir=\"rtl\">a</p><p dir=\"rtl\">b</p>\
             <p dir=\"rtl\" style=\"text-align:left\">c</p><p dir=\"rtl\" style=\"text-align:center\">d</p>\
             <p dir=\"rtl\" style=\"text-align:left\">e</p>",
        ),
        (
            "<p>intro</p><p style='text-align:right'>שלום</p><p style='text-align:left'>שלום</p>\
             <p dir=ltr style='text-align:right'>שלום</p>",
            "<p data-proseframe=\"\">intro</p><p dir=\"rtl\" data-attr-dir=\"auto\">שלום</p>\
             <p dir=\"rtl\" data-attr-dir=\"auto\" style=\"text-align:left\">שלום</p>\
             <p dir=\"ltr\" style=\"text-align:right\">שלום</p>",
        ),
    ]);
}

#[test]
fn a_blocks_language_is_read_from_it_or_what_wraps_it_and_a_soft_hyphen_stays_in_its_word() {
    each_copies_back_as(&[
        (
            r#"<p>intro</p><p xml:lang="fr-CA">a</p><h2 lang="en-GB">b</h2><ul><li lang="nl">c</li></ul>"#,
            r#"<p data-proseframe="">intro</p><p lang="fr-CA">a</p><h2 lang="en-GB">b</h2><ul><li lang="nl">c</li></ul>"#,
        ),
        (
            r#"<p>a <span lang="de">b</span></p><p lang="">c</p><p lang="no language">d</p><pre lang="de">e</pre>"#,
            r#"<p data-proseframe="">a b</p><p>c</p><p>d</p><pre><code>e</code></pre>"#,
        ),
        (
            "<p>intro</p><p lang=\"de\">Silben\u{ad}trennung</p>",
            "<p data-proseframe=\"\">intro</p><p lang=\"de\">Silben\u{ad}trennung</p>",
        ),
    ]);
}

const INTRO: &str = r#"<p data-proseframe="">intro</p>"#;
const TAB: &str = "<span style=\"white-space:pre;mso-tab-count:1\">\t</span>";

#[test]
fn word_tabs_tab_stops_and_a_browsers_kept_tab_survive_a_paste_and_the_next_copy() {
    let cases = [
        (
            "<p>intro</p><p class=MsoNormal style='tab-stops:center 3.0in right 6.5in'>00:01<span \
             style='mso-tab-count:1'>&nbsp;&nbsp;&nbsp; </span>Ada<span \
             style='mso-tab-count:2'>&nbsp; </span>so</p>",
            format!(
                "{INTRO}<p style=\"tab-stops:center 216pt right 468pt\">00:01{TAB}Ada{TAB}{TAB}so</p>"
            ),
        ),
        (
            "<p>intro</p><p style='tab-stops:decimal 72pt list .5in bar 3in 1.5in'>a</p>\
             <p style='tab-stops:54pt center 216pt decimal 28.125pt'>b</p>\
             <p style='tab-stops:1pc 2.54cm 50.8mm 300px 9em'>c</p>",
            format!(
                "{INTRO}<p style=\"tab-stops:decimal 72pt 108pt\">a</p>\
                 <p style=\"tab-stops:decimal 28.125pt 54pt center 216pt\">b</p>\
                 <p style=\"tab-stops:12pt 72pt 144pt 225pt\">c</p>"
            ),
        ),
        (
            "<p>a<span class=\"Apple-tab-span\">\t</span>b<span style=\"white-space:pre-wrap\">\t</span>c\td</p>",
            format!("<p data-proseframe=\"\">a{TAB}b{TAB}c d</p>"),
        ),
        (
            "<pre>a\tb</pre>",
            "<pre data-proseframe=\"\"><code>a\tb</code></pre>".to_owned(),
        ),
        (
            "<p>a<span style='mso-tab-count:9999'> </span>b</p>",
            format!("<p data-proseframe=\"\">a{}b</p>", TAB.repeat(64)),
        ),
    ];
    let cases: Vec<(&str, &str)> = cases
        .iter()
        .map(|(html, want)| (*html, want.as_str()))
        .collect();
    each_copies_back_as(&cases);
}

#[test]
fn a_hanging_indent_is_read_from_a_blocks_style_or_its_class_but_not_from_a_word_list_marker() {
    each_copies_back_as(&[
        (
            "<p>intro</p><p class=MsoNormal style='margin-left:1.0in;text-indent:-1.0in'>a</p>\
             <p style='margin-left:2.5in;text-indent:-2.0in'>b</p><h2 style='text-indent:-18pt'>c</h2>\
             <p style='text-indent:.5in'>d</p><ul><li style='text-indent:-28.8px'>e</li></ul>",
            "<p data-proseframe=\"\">intro</p><p style=\"margin-left:72pt;text-indent:-72pt\">a</p>\
             <p style=\"margin-left:144pt;text-indent:-144pt\">b</p>\
             <h2 style=\"margin-left:18pt;text-indent:-18pt\">c</h2><p>d</p>\
             <ul><li style=\"margin-left:21.6pt;text-indent:-21.6pt\">e</li></ul>",
        ),
        (
            "<style><!-- /* a note */ @page Wide {text-indent:-9in} \
             p.Hang, li.Hang, div.Hang {margin-left:1.0in; text-indent:-.5in; tab-stops:1.0in;} --></style>\
             <p>intro</p><p class=Hang>a</p><p class=Hang style='text-indent:0in'>b</p><p>c</p>",
            "<p data-proseframe=\"\">intro</p><p style=\"tab-stops:72pt;margin-left:36pt;text-indent:-36pt\">a</p>\
             <p style=\"tab-stops:72pt\">b</p><p>c</p>",
        ),
        (
            "<p class=MsoListParagraph style='margin-left:.5in;text-indent:-.25in;\
             mso-list:l0 level1 lfo1'>a</p>",
            r#"<ul data-proseframe=""><li>a</li></ul>"#,
        ),
    ]);
}

fn word_item(list: &str, level: u8, glyph: &str, text: &str) -> String {
    format!(
        "<p class=MsoListParagraph style='margin-left:.5in;text-indent:-.25in;\
         mso-list:l{list} level{level} lfo{list}'><!--[if !supportLists]--><span \
         style='mso-list:Ignore'>{glyph}<span style='font:7.0pt \"Times New Roman\"'>\
         &nbsp;&nbsp; </span></span><!--[endif]-->{text}<o:p></o:p></p>"
    )
}

#[test]
fn a_word_list_keeps_its_levels_whether_each_is_numbered_or_bulleted() {
    let cases: [(&[WordItem], &str); 3] = [
        (
            &[(1, "6.", "Oats"), (2, "a.", "Rolled"), (3, "i.", "By hand")],
            r#"doc(ol(li(p("Oats"), ol(li(p("Rolled"), ol(li(p("By hand"))))))))"#,
        ),
        (
            &[
                (1, "1.", "Oats"),
                (2, "a.", "Rolled"),
                (2, "b.", "Steel cut"),
                (3, "\u{b7}", "By hand"),
                (1, "2.", "Rye"),
            ],
            r#"doc(ol(li(p("Oats"), ol(li(p("Rolled")), li(p("Steel cut"), ul(li(p("By hand")))))), li(p("Rye"))))"#,
        ),
        (
            &[
                (1, "\u{b7}", "Oats"),
                (2, "1.", "Rolled"),
                (3, "\u{b7}", "By hand"),
            ],
            r#"doc(ul(li(p("Oats"), ol(li(p("Rolled"), ul(li(p("By hand"))))))))"#,
        ),
    ];
    for (items, want) in cases {
        let html: String = items
            .iter()
            .map(|(level, glyph, text)| word_item("1", *level, glyph, text))
            .collect();
        let ed = paste_html(EMPTY, &html);
        assert_eq!(render(ed.document(), None), want);
    }
}

#[test]
fn a_lists_start_its_items_values_and_its_marker_styles_survive_a_paste_and_the_next_copy() {
    let word = [
        word_item("1", 1, "4.", "Fourth"),
        word_item("1", 1, "5.", "Fifth"),
        "<p class=MsoNormal>A note between the questions<o:p></o:p></p>".to_owned(),
        word_item("1", 1, "6.", "Sixth"),
        word_item("2", 1, "A.", "Another list"),
        word_item("3", 1, "o", "A hollow bullet"),
        word_item("4", 1, "\u{a7}", "A square bullet"),
    ]
    .concat();
    each_copies_back_as(&[
        (
            "<ol start=\"4\" type=\"a\"><li>d</li><li style=\"list-style-type: upper-roman\">e</li>\
             <li value=\"9\">i</li></ol>",
            "<ol data-proseframe=\"\" start=\"4\" type=\"a\" style=\"list-style-type:lower-alpha\"><li>d</li>\
             <li style=\"list-style-type:upper-roman\">e</li><li value=\"9\">i</li></ol>",
        ),
        (
            "<ol type=\"A\"><li>a</li></ol><p>x</p><ol type=\"i\"><li>b</li></ol><p>x</p>\
             <ol type=\"I\"><li>c</li></ol><p>x</p><ol type=\"1\"><li>d</li></ol>",
            "<ol data-proseframe=\"\" type=\"A\" style=\"list-style-type:upper-alpha\"><li>a</li></ol><p>x</p>\
             <ol type=\"i\" style=\"list-style-type:lower-roman\"><li>b</li></ol><p>x</p>\
             <ol type=\"I\" style=\"list-style-type:upper-roman\"><li>c</li></ol><p>x</p><ol><li>d</li></ol>",
        ),
        (
            "<ol style=\"list-style: lower-roman inside\"><li>a</li></ol><p>x</p>\
             <ol style=\"list-style-type:upper-latin\"><li>b</li></ol>\
             <ul type=\"square\"><li>c</li></ul><p>x</p><ul style=\"list-style-type:disc\"><li>d</li></ul>",
            "<ol data-proseframe=\"\" type=\"i\" style=\"list-style-type:lower-roman\"><li>a</li></ol><p>x</p>\
             <ol type=\"A\" style=\"list-style-type:upper-alpha\"><li>b</li></ol>\
             <ul type=\"square\" style=\"list-style-type:square\"><li>c</li></ul><p>x</p><ul><li>d</li></ul>",
        ),
        (
            word.as_str(),
            "<ol data-proseframe=\"\" start=\"4\"><li>Fourth</li><li>Fifth</li></ol>\
             <p>A note between the questions</p>\
             <ol start=\"6\"><li data-attr-continue=\"true\">Sixth</li>\
             <li value=\"1\" style=\"list-style-type:upper-alpha\">Another list</li></ol>\
             <ul type=\"circle\" style=\"list-style-type:circle\"><li>A hollow bullet</li>\
             <li style=\"list-style-type:square\">A square bullet</li></ul>",
        ),
    ]);
}

#[test]
fn a_code_blocks_language_and_the_marks_no_plain_tag_names_survive_a_paste_and_the_next_copy() {
    each_copies_back_as(&[
        (
            r#"<pre><code class="hljs language-rust">fn main() {}</code></pre>"#,
            r#"<pre data-proseframe=""><code class="language-rust">fn main() {}</code></pre>"#,
        ),
        (
            "<pre><code>plain <code>marked</code> tail</code></pre>",
            r#"<pre data-proseframe=""><code>plain <code>marked</code> tail</code></pre>"#,
        ),
        (
            r#"<p><sup>up</sup> <sub>down</sub> <span style="font-variant:small-caps">caps</span></p>"#,
            r#"<p data-proseframe=""><sup>up</sup> <sub>down</sub> <span style="font-variant:small-caps">caps</span></p>"#,
        ),
    ]);
}

#[test]
fn each_source_apps_paste_arrives_with_its_headings_lists_marks_and_tabs() {
    let pastes = [
        (
            "Word",
            include_str!("fixtures/html/word.html"),
            "doc(p(\"The quarterly report is \", strong(\"ready\"), \" for \", strong(\"review\"), \".\"), \
             p(), ul(li(p(\"First item\"), ul(li(p(\"A nested bullet\"))))), \
             ol(li(p(\"A numbered item\"))), p(\"Signed, \", em(\"the management\")))",
        ),
        (
            "Google Docs",
            include_str!("fixtures/html/google-docs.html"),
            "doc(p(\"The quick \", strong(\"brown\"), \" fox \", em(\"jumps\")), p(\"\\n\"), \
             ul(li(p(\"Outer item\"), ul(li(p(\"Inner item\"))))), \
             p(\"See \", a({href: \"https://example.com/docs?a=1&b=2\"}, u(\"the docs\")), \" for more.\"))",
        ),
        (
            "Notion",
            include_str!("fixtures/html/notion.html"),
            "doc(h2(\"Setup\"), ul(li(p(\"Install the toolchain with \", code(\"rustup\"), \" first\")), \
             li(p(\"Then run the \", strong(\"whole\"), \" suite\"), ul(li(p(\"including the slow ones\"))))), \
             pre(\"fn main() {\\n    println!(\\\"hi & bye\\\");\\n}\"), p(\"Done & dusted.\"))",
        ),
        (
            "a browser",
            include_str!("fixtures/html/browser.html"),
            "doc(h1(\"Release notes\"), p(\"This build fixes \", strong(\"seventeen\"), \" bugs and adds \", \
             em(\"one\"), \" feature. See the \", \
             a({href: \"https://example.com/changelog?from=1&to=2\"}, \"full changelog\"), \" for details.\"), \
             blockquote(p(\"It is not a bug, it is an undocumented feature.\")), h2(\"Highlights\"), \
             ul(li(p(\"Faster startup\"), ol(li(p(\"Lazy font loading\")), li(p(\"Deferred index build\")))), \
             li(p(\"Fewer crashes\"))), \
             p(\"A div standing in for a paragraph, with \", code(\"inline_code()\"), \" in it.\"), \
             p(\"A wrapper div holding only another div.\"), p(\"Line one\\nline two\"), hr, \
             p(\"Struck \", s(\"out\"), \" and \", u(\"underlined\"), \".\"))",
        ),
    ];
    let wrong = pastes.iter().filter_map(|(app, html, want)| {
        let mut ed = paste_html(EMPTY, html);
        let got = render(ed.document(), None);
        let again = paste_html(EMPTY, &copied_whole(&mut ed));
        let back = render(again.document(), None);
        (got != *want || back != got.replace(r#"p("\n")"#, "p()"))
            .then(|| format!("{app}\n  got {got}\n want {want}\n back {back}"))
    });
    report(wrong.collect());

    let mut ed = paste_html(
        EMPTY,
        include_str!("../../../../fixtures/documents/word-hanging-tabs.html"),
    );
    let shape: Vec<(String, usize)> = ed
        .document()
        .blocks()
        .map(|info| {
            let text = ed.document().block_text(info.index).unwrap_or_default();
            (info.block.type_name.clone(), text.matches('\t').count())
        })
        .collect();
    let line = (builtin::PARAGRAPH.to_owned(), 2);
    assert_eq!(
        shape,
        [vec![(builtin::PARAGRAPH.to_owned(), 0)], vec![line; 4]].concat()
    );
    let html = copied_whole(&mut ed);
    let hung = "<p style=\"tab-stops:72pt;margin-left:144pt;text-indent:-144pt\">00:00:";
    assert_eq!(html.matches(hung).count(), 4, "{html}");
    assert!(
        html.starts_with("<p data-proseframe=\"\"><strong>Allotment"),
        "{html}"
    );
}

fn grows_in_step(what: &str, n: usize, input: impl Fn(usize) -> String) {
    let schema = Schema::builtin();
    let fastest = |html: &str| {
        (0..3)
            .map(|_| cpu_timed(|| std::hint::black_box(from_html(html, &schema))).1)
            .min()
            .expect("three runs")
    };
    let small = fastest(&input(n));
    let large = fastest(&input(10 * n));
    assert!(
        large < small * 40,
        "{what}: {small:?} for {n} units, {large:?} for ten times as many"
    );
}

#[test]
fn reading_html_takes_time_in_step_with_its_length_however_it_is_nested() {
    let schema = Schema::builtin();
    let texts = |html: &str| -> Vec<String> {
        let blocks = from_html(html, &schema).blocks;
        blocks.iter().map(|block| block.text()).collect()
    };

    let ampersands = |n| format!("<p>{}</p>", "&".repeat(n));
    grows_in_step("ampersands", 100_000, ampersands);
    assert_eq!(texts(&ampersands(1_000_000))[0].len(), 1_000_000);

    let deep = |n| format!("{}deep{}", "<b>".repeat(n), "</b>".repeat(n));
    grows_in_step("nested bold", 10_000, deep);
    assert_eq!(texts(&deep(100_000)), ["deep"]);

    let unclosed = |n| format!("{}text", "<div>".repeat(n));
    grows_in_step("unclosed divs", 10_000, unclosed);
    assert_eq!(texts(&unclosed(100_000)), ["text"]);

    let wide = |n| "<p>x</p>".repeat(n);
    grows_in_step("sibling paragraphs", 10_000, wide);
    assert_eq!(texts(&wide(100_000)).len(), 100_000);
}

#[test]
fn garbage_pastes_into_text_without_breaking_the_document_or_the_text_around_it() {
    let garbage = [
        "<",
        ">",
        "</>",
        "<>",
        "<!",
        "<!--",
        "<!-->",
        "<![if",
        "<p",
        "<p ",
        "<p =>",
        "<p ==\"\">x",
        "&",
        "&#;",
        "&#x;",
        "&#999999999;",
        "&#xFFFFFFFF;",
        "<a href=>x</a>",
        "<ul><ul><ul></li></ol></ul>",
        "<pre><code></pre></code>",
        "\u{fffd}<p>\u{0}</p>",
        "<p>\u{1f600}\u{200b}</p>",
    ];
    let wrong = garbage.iter().filter_map(|html| {
        let ed = paste_html(r#"doc(p("before <a>after"))"#, html);
        let text = ed.document().text();
        (!text.contains("before ") || !text.ends_with("after"))
            .then(|| format!("{html:?} left {text:?}"))
    });
    report(wrong.collect());
}
