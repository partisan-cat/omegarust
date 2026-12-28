# Registering OmegaQ at Google, Microsoft and Dropbox

Needed only for query sheets that are opened through one of these services, and only for the ones you use. Each is done once, by one person: the owner of OmegaQ, or somebody of a company
that wants its own registration. Everybody else only signs in. Registering costs nothing.

Files that SharePoint, OneDrive, Dropbox or Google Drive keep in a folder of the computer need nothing of this: choose "In a folder". Only Google Sheets are not files.

## Google

1. Open <https://console.cloud.google.com> with a Google account and make a new project, for example "OmegaQ".
2. Search for each of these three at the top, open it and press **Enable**: **Google Drive API**, **Google Sheets API**, **Google Picker API**.
3. In the menu, **Google Auth platform > Branding**, press **Get started**. App name: OmegaQ. Give your address where it asks for one. **Audience**: "External"; or "Internal" if
   only people of your own Google Workspace are to use it.
4. **Google Auth platform > Data Access > Add or remove scopes**: tick only `.../auth/drive.file` ("only the specific Google Drive files you use with this app"), then save.
5. Only for "External": under **Audience**, press **Publish app**. Until then only the test users that you add there can sign in, and Google ends each sign-in after seven days.
   For a first try, add yourself as a test user.
6. **Google Auth platform > Clients > Create client**, type **Desktop app**, any name, **Create**. Download its JSON file there.
7. In OmegaQ: **Review > Query sheet...**, "At Google", **Registration file...**, and choose that file. It goes into the library, so everybody who uses the same library has it.

## Microsoft (SharePoint and OneDrive)

1. Open <https://entra.microsoft.com> with an account of your company, and go to **App registrations > New registration**.
2. Name: OmegaQ. **Supported account types**: accounts in any organizational directory and personal Microsoft accounts. If it is only for your company, take the first choice
   ("this organizational directory only").
3. **Redirect URI**: choose **Public client/native (mobile & desktop)** and write `http://localhost`. Press **Register**.
4. **API permissions > Add a permission > Microsoft Graph > Delegated permissions**: tick `Files.ReadWrite.All`, `User.Read` and `offline_access`, and add them.
5. Copy the **Application (client) ID** from the **Overview** page. If you chose only your company in step 2, copy the **Directory (tenant) ID** too.
6. In OmegaQ: **Review > Query sheet...**, "In SharePoint or OneDrive", paste the ID (and the tenant ID), **Use this registration**.

Most companies let only an administrator allow a program to open files. If Microsoft's page says "Need admin approval", an administrator opens the registration (or **Enterprise applications > OmegaQ**) in
<https://entra.microsoft.com> and presses **Grant admin consent** under permissions, once for the whole company. Microsoft has no permission for a single chosen file that people can give by themselves, so it asks for all
files that the person can open; OmegaQ opens only the query sheet.

## Dropbox

1. Open <https://www.dropbox.com/developers/apps> and press **Create app**: **Scoped access**, **Full Dropbox**, and a name that nobody else has, for example "OmegaQ" with the name of your company.
2. Tab **Permissions**: tick `account_info.read`, `files.metadata.read`, `files.content.read`, `files.content.write` and `sharing.read`, then press **Submit**.
3. Tab **Settings**, **Redirect URIs**: add `http://localhost:47218/` exactly like this, with the last stroke.
4. There too, press **Enable additional users** if others are to use it. Until Dropbox has approved the program, up to 500 people can.
5. Copy the **App key** (not the secret). In OmegaQ: **Review > Query sheet...**, "In Dropbox", paste it, **Use this registration**.

If you change the permissions later, everybody has to sign out and in again.

## For released versions

Put what you have into secrets of the repository (Settings > Secrets and variables > Actions): the contents of Google's file as `OMEGAQ_GOOGLE_CLIENT`, Microsoft's client ID as `OMEGAQ_MICROSOFT_CLIENT`, and
Dropbox's app key as `OMEGAQ_DROPBOX_CLIENT`. The next version has them built in, and nobody has to say them any more. Do not put them into the repository.
