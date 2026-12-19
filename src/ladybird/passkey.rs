use crate::engine_api::*;
use serde::Deserialize;
impl PasskeyPrompt {
    /// Reads a step from the bridge's JSON; `None` when it is not one this build knows.
    #[must_use]
    pub fn parse(request_id: u64, json: &str) -> Option<Self> {
        #[derive(Deserialize)]
        struct Wire {
            rp_id: String,
            #[serde(flatten)]
            step: PasskeyStep,
        }
        let Wire { rp_id, step } = serde_json::from_str(json).ok()?;
        let valid = match &step {
            PasskeyStep::SecurityKey {
                qr_code: Some(code),
                ..
            } => code.is_square(),
            _ => true,
        };
        valid.then_some(Self {
            request_id,
            rp_id,
            step,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Option<PasskeyPrompt> {
        PasskeyPrompt::parse(7, json)
    }

    #[test]
    fn choice_lists_its_options() {
        let prompt = parse(
            r#"{"step":"choice","rp_id":"example.com","choice":"account_or_security_key","options":["ada","Use a security key"]}"#,
        )
        .expect("choice");
        assert_eq!(prompt.request_id, 7);
        assert_eq!(prompt.rp_id, "example.com");
        assert_eq!(
            prompt.step,
            PasskeyStep::Choice {
                choice: ChoiceKind::AccountOrSecurityKey,
                options: vec!["ada".into(), "Use a security key".into()],
            }
        );
    }

    #[test]
    fn security_key_step_reads_its_qr_code() {
        let modules = "10".repeat(21 * 21 / 2) + "1";
        let json = format!(
            r#"{{"step":"security_key","rp_id":"a.test","action":"create_passkey","phone":"shows_qr_code","qr_code":{{"size":21,"modules":"{modules}"}}}}"#
        );
        let Some(PasskeyPrompt {
            step:
                PasskeyStep::SecurityKey {
                    action,
                    qr_code: Some(code),
                    phone,
                },
            ..
        }) = parse(&json)
        else {
            panic!("security key step");
        };
        assert_eq!(action, SecurityKeyAction::CreatePasskey);
        assert_eq!(phone, Some(PhoneState::ShowsQrCode));
        assert!(code.is_dark(0, 0) && !code.is_dark(1, 0));
        assert!(!code.is_dark(21, 0), "outside the square is light");
    }

    #[test]
    fn security_key_step_without_a_phone_has_no_qr_code() {
        let prompt = parse(
            r#"{"step":"security_key","rp_id":"a.test","action":"sign_in","phone":null,"qr_code":null}"#,
        )
        .expect("security key");
        assert!(matches!(
            prompt.step,
            PasskeyStep::SecurityKey {
                qr_code: None,
                phone: None,
                ..
            }
        ));
    }

    #[test]
    fn a_qr_code_that_is_not_a_square_is_refused() {
        assert!(
            parse(
                r#"{"step":"security_key","rp_id":"a.test","action":"sign_in","phone":null,"qr_code":{"size":21,"modules":"101"}}"#
            )
            .is_none()
        );
    }

    #[test]
    fn pin_and_message_steps_parse() {
        let pin =
            parse(r#"{"step":"pin","rp_id":"a.test","reason":"new_browser_pin","shortest":6}"#)
                .expect("pin");
        assert_eq!(
            pin.step,
            PasskeyStep::Pin {
                reason: PinReason::NewBrowserPin,
                shortest: 6
            }
        );
        let message =
            parse(r#"{"step":"message","rp_id":"a.test","message":"security_key_pin_blocked"}"#)
                .expect("message");
        assert_eq!(
            message.step,
            PasskeyStep::Message {
                message: PasskeyMessage::SecurityKeyPinBlocked
            }
        );
    }

    #[test]
    fn a_succeeded_step_parses() {
        let prompt = parse(r#"{"step":"succeeded","rp_id":"a.test"}"#).expect("succeeded");
        assert_eq!(prompt.step, PasskeyStep::Succeeded);
        assert_eq!(prompt.rp_id, "a.test");
    }

    #[test]
    fn unknown_steps_are_refused() {
        assert!(parse(r#"{"step":"hologram","rp_id":"a.test"}"#).is_none());
        assert!(parse("not json").is_none());
    }
}
