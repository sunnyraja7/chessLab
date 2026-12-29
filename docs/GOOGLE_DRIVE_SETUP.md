# Google Drive Backup Setup Guide (Free, No Credit Card)

This guide walks you through creating your own **free** Google Cloud credentials so you can connect a personal Google Drive backup without paying anything or giving any app access to the rest of your Google Drive.

> **Important privacy note:** Core CHESSLAB stays 100% offline with zero cloud services, telemetry, or logins required. This guide is only for setting up optional personal Google Drive backup credentials that you control yourself.

---

## Before You Start

- **Cost:** **\$0.00 (free).** You do **not** need a billing account or a credit card. If any page asks for payment info, stop and go back — you do not need it.
- **Safety:** We will use Google's smallest possible Drive permission (`drive.file`). That permission only lets the app see and update files **it creates itself**. It cannot read your existing photos, documents, emails, or other Drive files.
- **Time needed:** About 10 minutes.

---

## Step 1: Create a Free Google Cloud Project

1. Open [https://console.cloud.google.com/](https://console.cloud.google.com/) in your web browser and sign in with your Google account.
2. If it is your first visit, accept the free Terms of Service when prompted. (Do **not** click any "Start free trial" or "Add billing" banner — you don't need it.)
3. At the top left, click the **project picker** dropdown (next to the Google Cloud logo).
4. Click **New Project**.
5. For **Project name**, type `CHESSLAB Backup`.
6. Leave **Location** as is, then click **Create**.
7. Wait a few seconds until the notification appears, then make sure **`CHESSLAB Backup`** is selected in the top-left project picker.

---

## Step 2: Turn On the Google Drive API

1. In the search bar at the top of the page, type **Google Drive API**.
2. Click **Google Drive API** in the search results.
3. Click the blue **Enable** button.
4. Wait a few seconds until you see the Google Drive API dashboard. (No credit card or billing setup is required.)

---

## Step 3: Set Up the OAuth Consent Screen (`drive.file` Scope)

Google calls this section **Google Auth Platform** (or **OAuth consent screen** in the left menu under **APIs & Services**).

1. In the left menu, open **APIs & Services → OAuth consent screen** (or **Google Auth Platform → Overview**).
2. If asked to click **Get Started**, do so and fill in:
   - **App name:** `CHESSLAB Backup`
   - **User support email:** choose your own Gmail address
   - **Audience / User type:** choose **External** (unless you use a paid Google Workspace account and want Internal)
   - **Developer contact email:** enter your own Gmail address
3. Click **Save and Continue** / **Create** through the basic info screen.
4. Open the **Data Access** (or **Scopes**) section and click **Add or remove scopes**.
5. Scroll to the **Manually add scopes** box and paste this exact line:
   ```text
   https://www.googleapis.com/auth/drive.file
   ```
6. Click **Add to table**, then click **Update** (and **Save**).
7. Confirm that `.../auth/drive.file` is listed under **Your non-sensitive scopes**.
   - **Non-sensitive** means Google treats it as low-risk: the app only touches backup files it creates, never the rest of your Drive.

---

## Step 4: Switch Publishing Status from Testing → In Production

> **Do not skip this step!** While your app is left in **Testing** mode, Google forces your sign-in to **expire every 7 days**, so you would have to sign in again every week.

1. In the left menu under **Google Auth Platform** (or **OAuth consent screen**), click **Audience** (or look for **Publishing status**).
2. Find **Publishing status** (it starts as **Testing**).
3. Click **Publish app** and confirm.
4. Your status should now read **In production**.

**What about Google's "Unverified app" warning?**
Because this is your own personal app and you haven't submitted it to Google's public app directory, the first time you sign in Google will show a screen saying **"Google hasn't verified this app"**. That is completely normal for a personal app you created yourself:
- Click **Advanced**
- Click **Go to CHESSLAB Backup (unsafe)**
- Review that the only permission requested is files created by the app, then click **Continue**.

Because `drive.file` is a **non-sensitive** scope, you do **not** need a paid security review just to back up your own personal files.

---

## Step 5: Create a Desktop App OAuth Client

1. In the left menu, go to **APIs & Services → Credentials** (or **Google Auth Platform → Clients**).
2. Click **+ Create Credentials → OAuth client ID** (or **+ Create client**).
3. For **Application type**, choose **Desktop app**.
   - Do **not** choose "Web application" — desktop backup tools use the **Desktop app** type.
4. For **Name**, type `CHESSLAB Desktop`.
5. Click **Create**.
6. A pop-up will show your **Client ID** and **Client secret**.
   - Click **Download JSON** and save the file to a private folder on your own computer (outside any GitHub/code folder).
   - Keep the **Client ID** and **Client secret** handy for when you enter them in your backup settings.

> **Why is there a Client secret for a Desktop app?**
> Even when an app uses **PKCE** (the modern security method for desktop sign-in), Google's Desktop OAuth token server still requires the `client_secret` field to be sent along with the `client_id`. Google explicitly classifies Desktop app secrets as *non-confidential* helper identifiers rather than true passwords — still, treat them carefully and never publish them online.

---

## Step 6: Keep Your Credentials Strictly Out of GitHub

Follow these simple rules to stay safe:

- **Never** commit your downloaded `client_secret_*.json` file to GitHub or any git repository.
- **Never** put your Client ID or Client secret inside `.md` docs, issues, pull requests, screenshots, or `.env` files that get uploaded.
- Store the downloaded JSON file only in your private local folder (for example, your Documents folder or the app's private local config folder outside any repo).
- **If you ever accidentally upload or share a credential:**
  1. Go back to **APIs & Services → Credentials** in Google Cloud Console.
  2. Click the trash/delete icon next to the leaked **CHESSLAB Desktop** OAuth client (or reset its secret).
  3. Create a fresh **Desktop app** OAuth client using Step 5.

---

## Troubleshooting

| Problem | Easy Fix |
| --- | --- |
| Sign-in stops working after 7 days | Go to **OAuth consent screen / Audience** and make sure **Publishing status** is **In production** (Step 4). |
| "Access blocked: app has not completed verification" | Click **Advanced → Go to CHESSLAB Backup (unsafe)** when signing in as the app owner. If it still blocks you while in **Testing**, add your Gmail address under **Test users** or publish to **In production**. |
| Error saying `client_secret is missing` | Make sure you created a **Desktop app** client and provided both the **Client ID** and **Client secret** (Step 5). Google requires `client_secret` even with PKCE. |
| Google asks for a credit card or billing account | You clicked the wrong feature or free-trial banner. Close it — enabling **Google Drive API** and creating an OAuth client are completely free. |
| You want to revoke access completely | Visit [https://myaccount.google.com/permissions](https://myaccount.google.com/permissions), find **CHESSLAB Backup**, and click **Delete all connections**. |
