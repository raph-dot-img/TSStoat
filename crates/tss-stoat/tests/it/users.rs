use tss_stoat::model::{
    ContentReportReason, FieldsUser, Presence, RelationshipStatus, ReportedContent,
    UserReportReason, UserStatus,
};
use tss_stoat::{ApiErrorKind, ChannelEdit, Error, NewGroup, ProfileEdit, ProfileText};

use crate::{click, client, id, mock, pair};

#[tokio::test]
async fn friendship_goes_through_its_states() {
    let mock = mock().await;
    let (a, b) = (mock.create_user("alice"), mock.create_user("bob"));
    let (alice, bob) = (client(&mock, &a).await, client(&mock, &b).await);
    let (alice_id, bob_id) = (id(&a.id), id(&b.id));

    assert!(alice.send_friend_request("bob", &click()).await.is_err());
    let user = alice
        .send_friend_request("bob#0001", &click())
        .await
        .unwrap();
    assert_eq!(user.relationship, RelationshipStatus::Outgoing);
    assert_eq!(
        bob.fetch_user(&alice_id).await.unwrap().relationship,
        RelationshipStatus::Incoming
    );
    assert_eq!(
        bob.accept_friend(&alice_id, &click())
            .await
            .unwrap()
            .relationship,
        RelationshipStatus::Friend
    );
    let again = alice.accept_friend(&bob_id, &click()).await;
    assert!(matches!(
        again,
        Err(Error::Api {
            status: 409,
            kind: ApiErrorKind::AlreadyFriends
        })
    ));
    assert_eq!(alice.fetch_self().await.unwrap().relations.len(), 1);

    assert_eq!(
        alice
            .remove_friend(&bob_id, &click())
            .await
            .unwrap()
            .relationship,
        RelationshipStatus::None
    );
    assert_eq!(
        alice
            .block_user(&bob_id, &click())
            .await
            .unwrap()
            .relationship,
        RelationshipStatus::Blocked
    );
    assert_eq!(
        bob.fetch_user(&alice_id).await.unwrap().relationship,
        RelationshipStatus::BlockedOther
    );
    assert_eq!(
        alice
            .unblock_user(&bob_id, &click())
            .await
            .unwrap()
            .relationship,
        RelationshipStatus::None
    );
    mock.assert_no_violation();
}

#[tokio::test]
async fn profile_is_edited() {
    let pair = pair().await;
    let edit = ProfileEdit {
        display_name: Some("Alice A.".into()),
        pronouns: Some("they/them".into()),
        status: Some(UserStatus {
            text: Some("busy".into()),
            presence: Some(Presence::Focus),
        }),
        profile: Some(ProfileText {
            content: Some("Hello".into()),
            background: None,
        }),
        ..ProfileEdit::default()
    };
    let user = pair.alice.edit_self(&edit, &click()).await.unwrap();
    assert_eq!(user.display_name.as_deref(), Some("Alice A."));
    assert_eq!(user.status.unwrap().presence, Some(Presence::Focus));
    let alice = id(&pair.alice_user.id);
    let profile = pair.bob.fetch_profile(&alice).await.unwrap();
    assert_eq!(profile.content.unwrap().as_str(), "Hello");

    let remove = vec![FieldsUser::DisplayName, FieldsUser::StatusText];
    let user = pair
        .alice
        .edit_self(
            &ProfileEdit {
                remove,
                ..ProfileEdit::default()
            },
            &click(),
        )
        .await
        .unwrap();
    assert_eq!((user.display_name, user.status.unwrap().text), (None, None));
    assert_eq!(pair.bob.fetch_user_flags(&alice).await.unwrap(), 0);
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn conversations_and_groups() {
    let pair = pair().await;
    let bob = id(&pair.bob_user.id);
    // The same channel comes back.
    assert_eq!(
        pair.alice.open_dm(&bob, &click()).await.unwrap().id(),
        &pair.dm
    );
    pair.alice
        .send_message(&pair.dm, &crate::text_message("hello"), &click())
        .await
        .unwrap();
    assert_eq!(pair.alice.fetch_dms().await.unwrap().len(), 1);

    let group = NewGroup {
        name: "Team".into(),
        description: Some("d".into()),
        users: vec![bob.clone()],
    };
    let group = pair
        .alice
        .create_group(&group, &click())
        .await
        .unwrap()
        .id()
        .clone();
    assert_eq!(
        pair.alice.fetch_group_members(&group).await.unwrap().len(),
        2
    );
    assert_eq!(
        pair.alice.fetch_mutual(&bob).await.unwrap().channels,
        std::slice::from_ref(&group)
    );
    let edit = ChannelEdit {
        name: Some("Crew".into()),
        ..ChannelEdit::default()
    };
    pair.alice
        .edit_channel(&group, &edit, &click())
        .await
        .unwrap();

    let carol = pair.mock.create_user("carol");
    let carol_id = id(&carol.id);
    let refused = pair
        .alice
        .add_group_member(&group, &carol_id, &click())
        .await;
    assert!(matches!(
        refused,
        Err(Error::Api {
            kind: ApiErrorKind::NotFriends,
            ..
        })
    ));
    pair.mock.befriend(&pair.alice_user, &carol);
    pair.alice
        .add_group_member(&group, &carol_id, &click())
        .await
        .unwrap();
    pair.alice
        .remove_group_member(&group, &bob, &click())
        .await
        .unwrap();
    let members = pair.alice.fetch_group_members(&group).await.unwrap();
    assert!(members.iter().all(|member| member.id != bob) && members.len() == 2);
    assert!(matches!(
        pair.bob.fetch_channel(&group).await,
        Err(Error::Api { status: 403, .. })
    ));

    pair.alice
        .delete_channel(&group, true, &click())
        .await
        .unwrap();
    let carol = client(&pair.mock, &carol).await;
    let tss_stoat::model::Channel::Group(left) = carol.fetch_channel(&group).await.unwrap() else {
        panic!("group")
    };
    assert_eq!((left.owner, left.name.as_str()), (carol_id, "Crew"));
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn content_is_reported() {
    let pair = pair().await;
    let message = pair.mock.post(pair.dm.as_str(), &pair.bob_user.id, "spam");
    let reports = [
        ReportedContent::Message {
            id: id(&message),
            report_reason: ContentReportReason::UnsolicitedSpam,
        },
        ReportedContent::User {
            id: id(&pair.bob_user.id),
            report_reason: UserReportReason::Impersonation,
            message_id: None,
        },
    ];
    for report in reports {
        pair.alice
            .report_content(&report, "context", &click())
            .await
            .unwrap();
    }
    pair.mock.assert_no_violation();
}
