//! Speed of the interface. Alone in its process: Cargo runs one test program at a
//! time, so the other browsers do not take the processor during the measure.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[allow(dead_code)]
mod support;

use std::time::Duration;
use support::demo::{PASSPHRASE, channel, message, server_channel};
use support::{no_problem, sign_in, start};
use tss_ipc::*;

fn message_id(number: i64) -> MessageId {
    message(&format!("n{number:04}"), "salon000", "bob", 0, "").id
}

/// Long lists do not slow the page. The limits are wide, because the machine
/// of a test can be slow. `--nocapture` shows the real times.
#[tokio::test]
async fn long_lists_stay_fast() {
    let (demo, launcher) = start().await;
    {
        let mut state = demo.state();
        for i in 0..200 {
            let view = server_channel(&format!("salon{i:03}"), &format!("salon-{i:03}"));
            state.channels.insert(view.id.clone(), view);
        }
        let texts = (0..1_000).map(|i| {
            let author = if i % 7 < 4 { "alice" } else { "bob" };
            let text = format!("Message numéro {i}, avec **du gras** et https://a.example/{i}");
            message(&format!("n{i:04}"), "salon000", author, i * 60_000, &text)
        });
        state.messages.insert(channel("salon000"), texts.collect());
    }
    let mut browser = sign_in(&launcher, 1280, 800).await;
    let b = &mut browser;
    b.eval(
        "window.slowest = 0; new PerformanceObserver(list => { for (const e of list.getEntries()) \
         window.slowest = Math.max(window.slowest, e.duration); }).observe({ type: 'longtask' })",
    )
    .await;
    let mut report = Vec::new();
    let mut watch = std::time::Instant::now();
    let mut lap = |name: &str, most: u64| {
        let time = watch.elapsed();
        report.push(format!("{name}: {time:?}"));
        assert!(time < Duration::from_millis(most), "{report:#?}");
        watch = std::time::Instant::now();
    };

    b.click("Club des Galets").await;
    b.wait(
        "[...document.querySelectorAll('.panel')].some(p => p.textContent.includes('salon-199'))",
    )
    .await;
    lap("server with 200 channels", 2_000);
    b.click("salon-000").await;
    b.wait_text("Message numéro 999").await;
    lap("conversation", 5_000);
    b.wait("(() => { const t = document.querySelector('.timeline'); return t.scrollTop > 0 && t.scrollHeight - t.scrollTop - t.clientHeight < 5; })()")
        .await;
    // The reader goes up to the first message. Each page keeps the place: the
    // message that was at the top stays in view, even when the end is cut.
    for first in (0..19).rev().map(|page| page * 50) {
        let top = format!("document.querySelector('#m-{}')", message_id(first + 50));
        b.eval("document.querySelector('.timeline').scrollTop = 0")
            .await;
        b.wait(&format!(
            "document.querySelector('.timeline').innerText.includes('Message numéro {first},') \
             && Math.abs({top}.getBoundingClientRect().top \
             - document.querySelector('.above').getBoundingClientRect().bottom) < 120"
        ))
        .await;
    }
    lap("1000 messages upwards", 20_000);
    b.click("Revenir aux messages récents").await;
    b.wait_text("Message numéro 999").await;
    lap("back to the end", 2_000);
    for i in 1_000..2_000 {
        let text = format!("Message numéro {i}");
        demo.receive(message(
            &format!("n{i:04}"),
            "salon000",
            "bob",
            i * 60_000,
            &text,
        ));
        if i % 100 == 99 {
            b.wait_text(&text).await;
        }
    }
    lap("1000 new messages", 20_000);
    b.click_css("#composer").await;
    b.insert("je tape").await;
    b.wait("document.querySelector('#composer').value === 'je tape'")
        .await;
    lap("typing", 1_000);
    b.wait("document.querySelectorAll('.message').length === 300")
        .await;
    b.click("Verrouiller").await;
    b.wait_text("Coffre verrouillé").await;
    b.fill("Phrase secrète", PASSPHRASE).await;
    lap("lock", 2_000);
    b.click("Déverrouiller").await;
    b.wait("document.querySelector('.panel')?.textContent.includes('Sortie kayak')")
        .await;
    lap("unlock", 2_000);
    println!("{report:#?}");
    println!("slowest task: {} ms", b.eval("window.slowest").await);
    no_problem(b);
}
