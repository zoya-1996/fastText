//! The page where Feishu is connected: the app's own id and secret, signing
//! in, and where what is pushed goes. What the fields do is in
//! `workspace/feishu.rs`.

use super::*;

/// How wide what is to be copied over to Feishu's console is shown.
const TO_COPY_WIDTH: Pixels = px(300.);

impl Workspace {
    /// The user's Feishu: the app they registered there, what has to be
    /// done with it on Feishu's side, their word that it may act for them,
    /// and where pushed documents go. How far all that has come is said
    /// beside the name of the first group.
    pub(super) fn render_feishu_page(&self, cx: &mut Context<Self>) -> Div {
        let setup = self.feishu_setup(cx);
        groups()
            .child(headed_group(
                "应用",
                feishu_state(setup, cx),
                self.feishu_app_card(cx),
                cx,
            ))
            .child(group(
                Some("在飞书那边要做的"),
                self.feishu_steps_card(cx),
                cx,
            ))
            .child(group(Some("登录"), self.feishu_account_card(setup, cx), cx))
            .child(group(Some("推送"), self.feishu_sending_card(setup, cx), cx))
    }

    /// The app the user registered with Feishu: its id and its secret.
    fn feishu_app_card(&self, cx: &mut Context<Self>) -> Div {
        self.card(cx)
            .py_5()
            .gap_4()
            .child(form_line("App ID", FIELD_HEIGHT, cx).child(field(
                "feishu-app-id",
                Input::new(&self.feishu.app_id),
                cx,
            )))
            .child(
                form_line("密钥", FIELD_HEIGHT, cx).child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1p5()
                        .child(field(
                            "feishu-secret",
                            Input::new(&self.feishu.secret).mask_toggle(),
                            cx,
                        ))
                        .child(about("应用的 App Secret，只存在这台电脑上", cx)),
                ),
            )
    }

    /// What has to be done on Feishu's side before signing in, a step at
    /// a time, with what each needs carried over ready to be copied.
    fn feishu_steps_card(&self, cx: &mut Context<Self>) -> Div {
        let wiki = self.reads_feishu_wikis();
        let scopes: Vec<SharedString> = feishu::scopes(wiki)
            .into_iter()
            .map(SharedString::from)
            .collect();
        let to_grant = if wiki {
            "在应用的“权限管理”里开通下面七项。点“批量导入”，把拷贝到的内容贴进去，可以一次开通。"
        } else {
            "在应用的“权限管理”里开通下面六项。点“批量导入”，把拷贝到的内容贴进去，可以一次开通。"
        };
        let redirect = feishu::redirect_uri(None);
        self.card(cx)
            .py_5()
            .gap_5()
            .child(
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(div().flex_1().min_w_0().child(step(
                        "1",
                        "建一个应用",
                        "在飞书开发者后台建一个“企业自建应用”，把“凭证与基础信息”里的 App ID 和 App Secret 填到上面。",
                        cx,
                    )))
                    .child(soft(
                        Button::new("feishu-console")
                            .label("打开开发者后台")
                            .on_click(|_, _, cx| cx.open_url(feishu::DEVELOPER_CONSOLE)),
                        cx,
                    )),
            )
            .child(
                step(
                    "2",
                    "开通权限",
                    to_grant,
                    cx,
                )
                .child(to_copy(
                    "feishu-copy-scopes",
                    scopes,
                    feishu::scopes_to_import(wiki),
                    cx,
                )),
            )
            .child(
                // One leave more, for those who want it: asked of an app
                // that was not granted it, Feishu lets no one in.
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(div().flex_1().min_w_0().child(step(
                        "＋",
                        "也从知识库的链接打开",
                        "要多一项权限 wiki:wiki:readonly（查看知识库）。先在“权限管理”里开通它并发布，再打开这个开关、重新登录一次。没开通就打开，飞书的授权页会报错，登录不上：关掉它就和原来一样。",
                        cx,
                    )))
                    .child(
                        div().pt_0p5().flex_shrink_0().child(
                            Switch::new("feishu-wiki")
                                .checked(wiki)
                                .on_click(cx.listener(|this, wiki: &bool, _, cx| {
                                    this.set_feishu_wikis(*wiki, cx);
                                })),
                        ),
                    ),
            )
            .child(
                step(
                    "3",
                    "加上回调地址",
                    "在应用的“安全设置”里，把这个地址加到“重定向 URL”，登录时飞书把浏览器送回这里。同一页有“刷新 user_access_token”的开关的话，让它开着。",
                    cx,
                )
                .child(to_copy(
                    "feishu-copy-redirect",
                    vec![redirect.clone().into()],
                    redirect,
                    cx,
                )),
            )
            .child(step(
                "4",
                "发布应用",
                "在“版本管理与发布”里发布一个版本，可用范围里要有你自己；企业里可能要等管理员审核。之后回到这里登录。",
                cx,
            ))
    }

    /// Signing in and out: what the button is and what it waits for, and
    /// under it what went wrong the last time, if anything did.
    fn feishu_account_card(&self, setup: FeishuSetup, cx: &mut Context<Self>) -> Div {
        let failed = cx.theme().danger;
        let about_login: SharedString = match setup {
            FeishuSetup::Waiting => "浏览器已经打开飞书的授权页，在那里同意之后这里会自己变成已登录。那边报错的话，多半是上面的权限或回调地址还没配好：改好之后点取消，再登录一次".into(),
            FeishuSetup::LoggedIn => "推送的文档归你自己，放在你的空间里".into(),
            // The button cannot be pressed yet: say what it waits for.
            setup => setup
                .keeps_from_logging_in()
                .unwrap_or("在浏览器里同意一次；之后推送的文档归你自己")
                .into(),
        };
        let can_log_in = !matches!(setup, FeishuSetup::NoAppId | FeishuSetup::NoSecret);
        let login_button = match setup {
            FeishuSetup::Waiting => soft(
                Button::new("feishu-cancel-login")
                    .label("取消")
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_feishu_login(cx))),
                cx,
            )
            .into_any_element(),
            FeishuSetup::LoggedIn => soft(
                Button::new("feishu-log-out").label("退出登录").on_click(
                    cx.listener(|this, _, window, cx| this.log_out_of_feishu(window, cx)),
                ),
                cx,
            )
            .into_any_element(),
            _ => Button::new("feishu-log-in")
                .primary()
                .label("登录飞书")
                .disabled(!can_log_in)
                .on_click(cx.listener(|this, _, window, cx| this.log_in_to_feishu(window, cx)))
                .into_any_element(),
        };
        self.card(cx)
            .child(
                described_row("飞书账号", Some(about_login), cx)
                    .child(div().flex_shrink_0().child(login_button)),
            )
            .when_some(self.feishu_login_trouble(), |card, trouble| {
                card.child(
                    v_flex()
                        .id("feishu-login-trouble")
                        .test_support()
                        .pb_4()
                        .gap_0p5()
                        .text_xs()
                        .text_color(failed)
                        .children(trouble.lines().map(|line| div().child(line.to_string()))),
                )
            })
    }

    /// Where what is pushed goes, and pushing the document that shows:
    /// how the last push went, and the way to what it made.
    fn feishu_sending_card(&self, setup: FeishuSetup, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (muted, connected, failed) = (theme.muted_foreground, theme.success, theme.danger);
        let push = self.feishu_push().clone();
        let (about_push, push_color): (SharedString, Hsla) = match &push {
            FeishuPush::NotYet => (
                setup
                    .keeps_from_pushing()
                    .unwrap_or(
                        "也在标题栏的纸飞机按钮和菜单“文件 → 推送到飞书”里。第一次推送新建一篇，之后同一个文件再推送，改的是飞书上原来那篇（只改这边改过的地方）；在飞书里改了，可以从同一个按钮拉回",
                    )
                    .into(),
                muted,
            ),
            FeishuPush::Pushing(title) => (format!("正在推送“{title}”…").into(), muted),
            FeishuPush::Done {
                title,
                updated,
                pictures,
                notes,
                ..
            } => {
                let mut said = if *updated {
                    format!("“{title}”的改动已推送到飞书上原来那篇")
                } else {
                    format!("“{title}”已推送")
                };
                if *pictures > 0 {
                    said.push_str(&format!("，连同 {pictures} 张本机的图片"));
                }
                for note in notes {
                    said.push('；');
                    said.push_str(note);
                }
                (said.into(), connected)
            }
            FeishuPush::Failed(why) => (format!("没有推送成功：{why}").into(), failed),
        };
        let pushed_to = match &push {
            FeishuPush::Done { url, .. } => Some(url.clone()),
            _ => None,
        };
        self.card(cx)
            .pt_5()
            .gap_2()
            .child(
                form_line("文件夹", FIELD_HEIGHT, cx).child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1p5()
                        .child(field(
                            "feishu-folder",
                            Input::new(&self.feishu.folder),
                            cx,
                        ))
                        .child(about(
                            "推送的文档放进哪个文件夹。不填就放在“我的空间”最外层；要放进某个文件夹，在浏览器里打开它，把地址贴到这里。",
                            cx,
                        )),
                ),
            )
            .child(
                h_flex()
                    .min_h(ROW_HEIGHT)
                    .py_2()
                    .gap_4()
                    .justify_between()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(NAME_MIN_WIDTH)
                            .gap_0p5()
                            .child("推送当前文档")
                            .child(
                                div()
                                    .id("feishu-push-state")
                                    .test_support()
                                    .text_xs()
                                    .text_color(push_color)
                                    .child(about_push),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_2()
                            .when_some(pushed_to, |this, url| {
                                this.child(soft(
                                    Button::new("feishu-open-pushed")
                                        .label("在飞书里打开")
                                        .on_click(move |_, _, cx| cx.open_url(&url)),
                                    cx,
                                ))
                            })
                            .child(soft(
                                Button::new("feishu-push")
                                    .label("推送")
                                    .loading(matches!(push, FeishuPush::Pushing(_)))
                                    .disabled(setup != FeishuSetup::LoggedIn)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.push_to_feishu(window, cx);
                                    })),
                                cx,
                            )),
                    ),
            )
    }
}

/// How far connecting Feishu has come, said beside the name of the first
/// group.
fn feishu_state(setup: FeishuSetup, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (state, color) = match setup {
        FeishuSetup::NoAppId => ("还差 App ID", theme.muted_foreground),
        FeishuSetup::NoSecret => ("还差 App Secret", theme.muted_foreground),
        FeishuSetup::LoggedOut => ("已填好，还没登录", theme.primary),
        FeishuSetup::Waiting => ("正在等你在浏览器里同意…", theme.muted_foreground),
        FeishuSetup::LoggedIn => ("已登录", theme.success),
    };
    h_flex()
        .id("feishu-state")
        .test_support()
        .gap_1p5()
        .child(div().size(px(6.)).rounded_full().bg(color))
        .child(state)
        .into_any_element()
}

/// One thing to do on Feishu's side: its number, what it is, and under
/// that whatever it needs.
fn step(number: &'static str, title: &'static str, line: &'static str, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .items_start()
        .gap_3()
        .child(
            h_flex()
                .flex_shrink_0()
                .size(px(20.))
                .justify_center()
                .rounded_full()
                .bg(theme.background)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(number),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .child(title)
                .child(about(line, cx)),
        )
}

/// Something to carry over to Feishu's console: what it is, in a well,
/// and a button that puts it on the clipboard.
fn to_copy(
    id: &'static str,
    shown: Vec<SharedString>,
    copied: String,
    cx: &Context<Workspace>,
) -> Div {
    let theme = cx.theme();
    let lines = v_flex()
        .flex_1()
        .min_w_0()
        .px_2p5()
        .py_1p5()
        .gap_0p5()
        .rounded(theme.radius + px(2.))
        .bg(theme.background)
        .text_xs()
        .children(shown.into_iter().map(|line| div().truncate().child(line)));
    let copy = Button::new(id)
        .ghost()
        .small()
        .label("拷贝")
        .on_click(cx.listener(move |_, _, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            window.push_notification(Notification::info("已拷贝。"), cx);
        }));
    div().w(TO_COPY_WIDTH).flex_shrink_0().child(
        h_flex()
            .items_start()
            .gap_2()
            .child(lines)
            .child(div().flex_shrink_0().child(copy)),
    )
}
