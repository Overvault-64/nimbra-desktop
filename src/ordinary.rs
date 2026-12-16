//! Who a Tuta account's message reaches as ordinary mail. Between Tuta's users mail is
//! end-to-end encrypted, to anyone else encrypted only on its way: before a message goes,
//! Tuta is asked which of its recipients are its users, and for the others the user
//! confirms first, over the composer (`ComposeAsk::Ordinary`) or on an assistant's sheet
//! (`AssistantSend`).

use super::*;

/// The recipients a message reaches as ordinary mail.
#[derive(Clone)]
pub(crate) struct Ordinary {
    who: Vec<String>,
    /// Tuta said so. Otherwise it could not be asked, and they may be its users.
    sure: bool,
}

impl Ordinary {
    /// Which of `outside` (`outside_tuta`) are not Tuta's users: `None` when all are.
    /// Blocking (network).
    fn among(client: Option<Arc<mail::Client>>, outside: Vec<String>) -> Option<Self> {
        let asked = client.map(|client| client.ordinary_recipients(&outside));
        let (who, sure) = match asked {
            Some(Ok(who)) => (who, true),
            _ => (outside, false),
        };
        (!who.is_empty()).then_some(Ordinary { who, sure })
    }

    /// What sending to them means.
    pub(super) fn detail(&self) -> SharedString {
        let who = short(&self.who.join(", "), 120);
        if self.sure {
            t!("compose-ordinary-detail", who = who)
        } else {
            t!("compose-ordinary-unsure", who = who)
        }
    }
}

/// The recipients of `outgoing`, sent from the Tuta account `account`, whose address does
/// not say whether they are Tuta's users: those outside its own domains. Nobody for another
/// provider's account, all of whose mail is ordinary.
pub(super) fn outside_tuta(
    accounts: &[crate::settings::AccountRef],
    account: &str,
    outgoing: &mail::Outgoing,
) -> Vec<String> {
    if !accounts.iter().any(|a| a.id == account && a.tuta) {
        return Vec::new();
    }
    let Ok((to, cc, bcc)) = outgoing.recipients() else {
        return Vec::new();
    };
    [to, cc, bcc]
        .concat()
        .into_iter()
        .filter(|address| !crate::tuta::is_tuta_address(address))
        .collect()
}

impl Nimbra {
    /// Asks Tuta who of `outside` gets the open composer's message as ordinary mail. Nobody:
    /// it goes, now or at the Send later time `at`; else the user confirms first.
    pub(super) fn look_up_ordinary(
        &mut self,
        client: Option<Arc<mail::Client>>,
        outside: Vec<String>,
        at: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        let Some(composer) = &mut self.compose else {
            return;
        };
        composer.checking = true;
        composer.error = None;
        let serial = composer.serial;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let asked = outside.clone();
            let ordinary = cx
                .background_executor()
                .spawn(async move { Ordinary::among(client, outside) })
                .await;
            this.update(cx, |this, cx| {
                this.on_serial(serial, cx, |this, cx| {
                    this.ordinary_looked_up(&asked, ordinary, at, cx)
                })
            })
            .ok();
        })
        .detach();
    }

    /// Tuta's answer for the open composer, `asked` about.
    fn ordinary_looked_up(
        &mut self,
        asked: &[String],
        ordinary: Option<Ordinary>,
        at: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        let Some(composer) = &mut self.compose else {
            return;
        };
        cx.notify();
        // Closed meanwhile (and opened again), or being closed: it is not sent.
        if !std::mem::take(&mut composer.checking) || self.compose_ask.is_some() {
            return;
        }
        let account = composer.account.as_ref().unwrap_or(&self.account_id);
        let outgoing = composer.outgoing(cx);
        // Other recipients typed meanwhile are asked about in turn.
        let same = outside_tuta(&self.settings.accounts, account, &outgoing) == asked;
        match ordinary {
            Some(ordinary) if same => {
                self.ask_in_composer(ComposeAsk::Ordinary { ordinary, at }, cx)
            }
            _ => self.send_at(at, same, cx),
        }
    }

    /// Sends the open composer's message now, or at the Send later time `at`.
    pub(super) fn send_at(&mut self, at: Option<i64>, confirmed: bool, cx: &mut Context<Self>) {
        match at {
            Some(at) => self.schedule_send(at, confirmed, cx),
            None => self.send_mail(confirmed, cx),
        }
    }

    /// An assistant asks to send one of its drafts: the user is asked (`show_assistant_send`)
    /// once it is known who gets it as ordinary mail.
    pub(super) fn ask_to_send_for_assistant(
        &mut self,
        asked: crate::mcp::SendAsked,
        cx: &mut Context<Self>,
    ) {
        let outgoing = mail::Outgoing::from(&asked.draft);
        let outside = outside_tuta(&self.settings.accounts, &asked.account, &outgoing);
        if outside.is_empty() {
            self.show_assistant_send(asked, None, cx);
            return;
        }
        let client = self.client_for(Some(&asked.account));
        cx.spawn(async move |this, cx| {
            let ordinary = cx
                .background_executor()
                .spawn(async move { Ordinary::among(client, outside) })
                .await;
            this.update(cx, |this, cx| this.show_assistant_send(asked, ordinary, cx))
                .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str, tuta: bool) -> crate::settings::AccountRef {
        crate::settings::AccountRef {
            shared_mailboxes: Vec::new(),
            nickname: String::new(),
            color: None,
            id: id.into(),
            email: format!("{id}@example.com"),
            name: String::new(),
            servers: None,
            oauth: None,
            aliases: Vec::new(),
            jmap: None,
            tuta,
            own: Default::default(),
        }
    }

    #[test]
    fn only_a_tuta_account_asks_about_addresses_outside_tuta() {
        let accounts = [account("tuta", true), account("other", false)];
        let outgoing = mail::Outgoing {
            to: "Ana <ana@Tuta.com>, bo@example.net".into(),
            bcc: "cy@example.org".into(),
            ..Default::default()
        };
        assert_eq!(
            outside_tuta(&accounts, "tuta", &outgoing),
            ["bo@example.net", "cy@example.org"]
        );
        assert!(outside_tuta(&accounts, "other", &outgoing).is_empty());
        let outgoing = mail::Outgoing {
            to: "ana@tuta.com".into(),
            ..Default::default()
        };
        assert!(outside_tuta(&accounts, "tuta", &outgoing).is_empty());
    }

    #[test]
    fn recipients_nobody_could_ask_about_are_still_confirmed() {
        let ordinary = Ordinary::among(None, vec!["bo@example.net".into()]).unwrap();
        assert!(!ordinary.sure);
        assert!(ordinary.detail().contains("bo@example.net"));
    }
}
